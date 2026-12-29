//! Console pane view-model: a per-session `vt100` terminal emulator fed with the daemon's
//! replay snapshot and live `session.output` chunks.

use std::fmt;
use std::num::NonZeroU16;

use hive_core::SessionState;
use iced::keyboard::key::Named;
use iced::keyboard::{Event as KeyEvent, Key, Modifiers};

/// Width of one monospace terminal cell in logical pixels.
pub const CELL_WIDTH: f32 = 8.0;
/// Height of one monospace terminal cell in logical pixels.
pub const CELL_HEIGHT: f32 = 17.0;
/// Minimum number of terminal columns.
pub const MIN_COLS: u16 = 20;
/// Maximum number of terminal columns.
pub const MAX_COLS: u16 = 400;
/// Minimum number of terminal rows.
pub const MIN_ROWS: u16 = 5;
/// Maximum number of terminal rows.
pub const MAX_ROWS: u16 = 200;
/// Number of scrollback history lines kept by the console terminal emulator.
pub const SCROLLBACK_LINES: usize = 2000;

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value.max(1)).expect("value is at least 1")
}

/// Mouse-selection range over the visible terminal grid.
///
/// Both endpoints are 0-based screen cells `(row, col)` in the currently displayed view, so a
/// selection made while scrolled back addresses the history rows on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Cell where the drag started.
    pub anchor: (u16, u16),
    /// Cell currently under the pointer.
    pub focus: (u16, u16),
}

impl Selection {
    /// Returns the endpoints in row-major order as `(start, end)`, where `start` is the earlier
    /// cell and `end` the later one; both are inclusive.
    pub fn normalized(&self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// Whether the cell `(row, col)` lies inside the selection, including both endpoints.
    pub fn contains(&self, row: u16, col: u16) -> bool {
        let (start, end) = self.normalized();
        let cell = (row, col);
        cell >= start && cell <= end
    }
}

/// Live terminal state of one session: parser, replay/live sequence dedupe and attachment flags.
pub struct ConsolePane {
    /// Session this console belongs to.
    pub session_id: String,
    parser: vt100::Parser,
    /// Last output sequence number applied to the parser (snapshot or live chunk).
    pub last_seq: u64,
    /// Current terminal width in columns.
    pub cols: u16,
    /// Current terminal height in rows.
    pub rows: u16,
    /// Whether the pane received a `sessions.terminal` snapshot and can consume live chunks.
    pub attached: bool,
    /// Whether the underlying console process is alive.
    pub alive: bool,
    /// Last known session state reported by the daemon.
    pub state: SessionState,
    /// Last error reported for the session, shown when the console is not alive.
    pub last_error: Option<String>,
    /// Active mouse selection over the displayed screen cells, if any.
    selection: Option<Selection>,
    /// Whether a mouse drag is in progress over the grid.
    ///
    /// Set by [`ConsolePane::begin_selection`] and cleared by [`ConsolePane::end_selection`] or
    /// [`ConsolePane::clear_selection`]. While a drag is active, live output arriving in
    /// [`ConsolePane::feed`] must not drop the selection or the drag and its copy-on-release
    /// silently stop working on a streaming console.
    dragging: bool,
}

impl fmt::Debug for ConsolePane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConsolePane")
            .field("session_id", &self.session_id)
            .field("last_seq", &self.last_seq)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("attached", &self.attached)
            .field("alive", &self.alive)
            .field("state", &self.state)
            .field("last_error", &self.last_error)
            .field("selection", &self.selection)
            .field("dragging", &self.dragging)
            .field("scrollback_offset", &self.scrollback_offset())
            .finish()
    }
}

impl ConsolePane {
    /// Creates an unattached console pane with an empty terminal of `cols` x `rows`.
    pub fn new(cols: u16, rows: u16) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            session_id: String::new(),
            parser: vt100::Parser::new(nonzero(rows), nonzero(cols), SCROLLBACK_LINES),
            last_seq: 0,
            cols,
            rows,
            attached: false,
            alive: false,
            state: SessionState::Starting,
            last_error: None,
            selection: None,
            dragging: false,
        }
    }

    /// Applies a `sessions.terminal` snapshot: recreates the parser at the reported size, feeds
    /// the replay ring and resets the sequence watermark. Any active selection is cleared
    /// because the screen contents are replaced.
    pub fn attach_replay(&mut self, seq: u64, bytes: &[u8], cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.parser = vt100::Parser::new(nonzero(rows), nonzero(cols), SCROLLBACK_LINES);
        self.parser.process(bytes);
        self.scroll_to_bottom();
        self.clear_selection();
        self.last_seq = seq;
        self.attached = true;
        self.alive = true;
    }

    /// Feeds one live output chunk unless it is not newer than `last_seq`.
    ///
    /// Any applied chunk can scroll the screen or rewrite the cells under a screen-cell
    /// selection, so an idle selection is cleared as soon as live output is applied; a stale
    /// highlight would otherwise sit over unrelated output and copy text that no longer matches
    /// what was highlighted. While a mouse drag is in progress (`dragging`, from
    /// [`ConsolePane::begin_selection`] until [`ConsolePane::end_selection`]) the selection is
    /// kept instead, so output streaming mid-drag does not abort the drag or the copy on
    /// release; once the drag ends, the next applied chunk clears the selection as usual.
    ///
    /// Returns `true` when bytes were applied.
    pub fn feed(&mut self, seq: u64, bytes: &[u8]) -> bool {
        if seq <= self.last_seq {
            return false;
        }
        let viewing = self.scrollback_offset();
        self.parser.process(bytes);
        if !self.dragging {
            self.clear_selection();
        }
        if self.parser.screen().alternate_screen() {
            self.set_scrollback_offset(0);
        } else if viewing > 0 {
            // `vt100` advances its own scrollback offset whenever rows are scrolled into
            // history, including when the history is already at capacity and the length no
            // longer grows. Trust that offset instead of recomputing an offset from the length
            // delta, which would discard the shift at full capacity and make the view drift by
            // one line per new output line. Clamp to the current history length as before.
            let anchored = self.parser.screen().scrollback();
            self.set_scrollback_offset(anchored);
        } else {
            // Leaving the alternate screen must not restore a stale history offset.
            self.set_scrollback_offset(0);
        }
        self.last_seq = seq;
        true
    }

    /// Resizes the terminal emulator when the size actually changed. Any active selection is
    /// cleared, even on a same-size resize, matching how every resize resets the scrollback
    /// position.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.clear_selection();
        if cols == self.cols && rows == self.rows {
            self.scroll_to_bottom();
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.set_size(nonzero(rows), nonzero(cols));
        self.scroll_to_bottom();
    }

    /// Marks a console detached (for example after losing the daemon connection) and clears any
    /// active selection.
    pub fn detach(&mut self) {
        self.attached = false;
        self.alive = false;
        self.clear_selection();
    }

    /// Applies a session state update; terminal states also mark the console not alive.
    pub fn set_state(&mut self, state: SessionState) {
        self.state = state;
        if state.is_terminal() {
            self.alive = false;
        }
    }

    /// Sets the last error text reported by the session summary.
    pub fn set_last_error(&mut self, error: Option<String>) {
        self.last_error = error;
    }

    /// Current scrollback offset in lines from the live bottom (0 means live screen).
    ///
    /// The alternate screen disables history scrolling and always reports `0`.
    pub fn scrollback_offset(&self) -> usize {
        let screen = self.parser.screen();
        if screen.alternate_screen() {
            0
        } else {
            screen.scrollback()
        }
    }

    fn set_scrollback_offset(&mut self, offset: usize) {
        let alternate = self.parser.screen().alternate_screen();
        let clamped = if alternate {
            0
        } else {
            offset.min(self.parser.screen().scrollback_len())
        };
        self.parser.screen_mut().set_scrollback(clamped);
    }

    /// Scrolls the history view up by `lines` toward older output (clamped to the history).
    pub fn scroll_up(&mut self, lines: usize) {
        let current = self.scrollback_offset();
        self.set_scrollback_offset(current.saturating_add(lines));
    }

    /// Scrolls the history view down by `lines` toward the live screen (clamped at zero).
    pub fn scroll_down(&mut self, lines: usize) {
        let current = self.scrollback_offset();
        self.set_scrollback_offset(current.saturating_sub(lines));
    }

    /// Scrolls up by one full screen page.
    pub fn scroll_page_up(&mut self) {
        self.scroll_up(usize::from(self.rows));
    }

    /// Scrolls down by one full screen page.
    pub fn scroll_page_down(&mut self) {
        self.scroll_down(usize::from(self.rows));
    }

    /// Scrolls to the oldest retained history line.
    pub fn scroll_to_top(&mut self) {
        let len = self.parser.screen().scrollback_len();
        self.set_scrollback_offset(len);
    }

    /// Returns to the live screen.
    pub fn scroll_to_bottom(&mut self) {
        self.set_scrollback_offset(0);
    }

    /// Starts a new selection anchored at the cell `(row, col)` with the focus on the same cell
    /// and marks a mouse drag as in progress until [`ConsolePane::end_selection`] or
    /// [`ConsolePane::clear_selection`].
    pub fn begin_selection(&mut self, row: u16, col: u16) {
        let cell = (row, col);
        self.selection = Some(Selection {
            anchor: cell,
            focus: cell,
        });
        self.dragging = true;
    }

    /// Moves the focus of the active selection to `(row, col)`; a no-op without a selection.
    pub fn update_selection(&mut self, row: u16, col: u16) {
        if let Some(selection) = &mut self.selection {
            selection.focus = (row, col);
        }
    }

    /// Marks the active mouse drag as finished (pointer button released, cursor left, focus
    /// lost). The selection itself stays, so the highlight remains visible after a copy; only
    /// the drag flag is cleared, and the next applied live output clears the selection. A no-op
    /// when no drag is active.
    pub fn end_selection(&mut self) {
        self.dragging = false;
    }

    /// Clears the active selection, if any, and ends any drag in progress.
    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.dragging = false;
    }

    /// Active selection over the displayed screen cells, if any.
    pub fn selection(&self) -> Option<Selection> {
        self.selection
    }

    /// Plain text of the active selection, or `None` when there is no selection, when the
    /// selection is a single cell (`anchor == focus`) or when the clamped selection yields no
    /// text. Whitespace-only selections are returned as-is and can still be copied.
    ///
    /// The endpoints are normalized, clamped to the current grid and re-normalized (clamping
    /// can collapse rows so a same-row selection would otherwise have `start_col > end_col`),
    /// then read from the displayed screen (including scrolled-back history) through
    /// [`vt100::Screen::contents_between`], whose exclusive `end_col` is passed as
    /// `end_col + 1`. Hard-wrapped rows contribute no newline; the text is returned as-is.
    pub fn selection_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (start, end) = selection.normalized();
        if start == end {
            return None;
        }
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let max_row = rows.get().saturating_sub(1);
        let max_col = cols.get().saturating_sub(1);
        let mut start_row = start.0.min(max_row);
        let mut end_row = end.0.min(max_row);
        let mut start_col = start.1.min(max_col);
        let mut end_col = end.1.min(max_col);
        if (start_row, start_col) > (end_row, end_col) {
            std::mem::swap(&mut start_row, &mut end_row);
            std::mem::swap(&mut start_col, &mut end_col);
        }
        let text = screen.contents_between(start_row, start_col, end_row, end_col + 1);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    /// Plain text contents of the visible screen (without trailing blank lines stripped).
    pub fn screen_text(&self) -> String {
        self.parser.screen().contents()
    }

    /// Borrows the underlying vt100 screen snapshot.
    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// Cursor position as `(row, col)`.
    pub fn cursor_position(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }

    /// Whether the terminal screen asks to show the cursor.
    pub fn cursor_visible(&self) -> bool {
        !self.parser.screen().hide_cursor()
    }
}

/// Computes the terminal grid size for the available pixel area.
///
/// Cell metrics are [`CELL_WIDTH`] x [`CELL_HEIGHT`]; columns are clamped to
/// [`MIN_COLS`]..=[`MAX_COLS`] and rows to [`MIN_ROWS`]..=[`MAX_ROWS`].
pub fn grid_size(available_width: f32, available_height: f32) -> (u16, u16) {
    let width = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        0.0
    };
    let height = if available_height.is_finite() {
        available_height.max(0.0)
    } else {
        0.0
    };
    let cols = (width / CELL_WIDTH).floor();
    let rows = (height / CELL_HEIGHT).floor();
    let cols = cols.min(f32::from(MAX_COLS)) as u16;
    let rows = rows.min(f32::from(MAX_ROWS)) as u16;
    (
        cols.clamp(MIN_COLS, MAX_COLS),
        rows.clamp(MIN_ROWS, MAX_ROWS),
    )
}

/// Mouse wheel-up button code as reported in xterm mouse protocol reports.
pub const MOUSE_WHEEL_UP: u8 = 64;
/// Mouse wheel-down button code as reported in xterm mouse protocol reports.
pub const MOUSE_WHEEL_DOWN: u8 = 65;

/// Encodes one mouse wheel event as a terminal mouse report.
///
/// Returns `None` when the child application has not enabled mouse reporting
/// ([`vt100::MouseProtocolMode::None`]). `col` and `row` are 0-based screen cells clamped to the
/// current terminal grid; the report carries 1-based coordinates plus [`MOUSE_WHEEL_UP`] or
/// [`MOUSE_WHEEL_DOWN`] and follows the screen's active [`vt100::MouseProtocolEncoding`].
pub fn encode_mouse_wheel(screen: &vt100::Screen, col: u16, row: u16, up: bool) -> Option<Vec<u8>> {
    if screen.mouse_protocol_mode() == vt100::MouseProtocolMode::None {
        return None;
    }
    let (rows, cols) = screen.size();
    let max_col = cols.get().saturating_sub(1);
    let max_row = rows.get().saturating_sub(1);
    let x = u32::from(col.min(max_col)) + 1;
    let y = u32::from(row.min(max_row)) + 1;
    let code = u32::from(if up { MOUSE_WHEEL_UP } else { MOUSE_WHEEL_DOWN });
    match screen.mouse_protocol_encoding() {
        vt100::MouseProtocolEncoding::Sgr => Some(format!("\x1b[<{code};{x};{y}M").into_bytes()),
        vt100::MouseProtocolEncoding::Default => {
            // Default (X10-style) reports carry raw bytes, so clamp the offset values to u8.
            let byte = |value: u32| value.saturating_add(32).min(u32::from(u8::MAX)) as u8;
            Some(vec![0x1b, b'[', b'M', byte(code), byte(x), byte(y)])
        }
        vt100::MouseProtocolEncoding::Utf8 => {
            let mut bytes = b"\x1b[M".to_vec();
            for value in [code, x, y] {
                let character = char::from_u32(value + 32).unwrap_or('\u{fffd}');
                let mut buffer = [0u8; 4];
                bytes.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
            Some(bytes)
        }
    }
}

/// Maps an Iced key event (with the active modifiers) to terminal input bytes.
///
/// Returns `None` for key releases, modifier-only events and unmapped combinations. Printable
/// text is forwarded as UTF-8 when no Ctrl/Alt/Super modifier is held; Ctrl and Alt follow the
/// usual xterm encodings, and named editing/navigation/function keys emit their ANSI sequences.
/// Plain Enter sends CR (`\r`, submit), while Ctrl+Enter / Shift+Enter send LF (`\n`), the
/// terminal equivalent of pi's `ctrl+j` newline binding; Alt is prepended as ESC afterwards.
pub fn encode_key(event: &KeyEvent, modifiers: Modifiers) -> Option<Vec<u8>> {
    let KeyEvent::KeyPressed {
        key,
        text,
        modifiers: event_modifiers,
        ..
    } = event
    else {
        return None;
    };
    // Prefer the explicitly passed modifiers, but fall back to the event's modifiers when the
    // caller passes an empty set (which lets tests construct events in either style).
    let modifiers = if modifiers.is_empty() {
        *event_modifiers
    } else {
        modifiers
    };
    if modifiers.logo() {
        return None;
    }

    let ctrl = modifiers.control();
    let alt = modifiers.alt();
    let shift = modifiers.shift();

    let base: Vec<u8> = match key {
        Key::Named(named) => named_key_bytes(*named, ctrl, shift)?,
        Key::Character(character) => {
            if ctrl {
                ctrl_character(character)?
            } else if alt {
                character.as_bytes().to_vec()
            } else if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                text.as_bytes().to_vec()
            } else if character.is_empty() {
                return None;
            } else {
                character.as_bytes().to_vec()
            }
        }
        Key::Unidentified => return None,
    };

    if base.is_empty() {
        return None;
    }
    if alt {
        let mut bytes = Vec::with_capacity(base.len() + 1);
        bytes.push(0x1b);
        bytes.extend_from_slice(&base);
        Some(bytes)
    } else {
        Some(base)
    }
}

fn ctrl_character(character: &str) -> Option<Vec<u8>> {
    let first = character.chars().next()?;
    let lower = first.to_ascii_lowercase();
    let code = match lower {
        'a'..='z' => Some((lower as u8) - b'a' + 1),
        '@' | ' ' => Some(0x00),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' => Some(0x1e),
        '_' => Some(0x1f),
        _ => None,
    }?;
    Some(vec![code])
}

/// Maps a named key to its terminal bytes; modified Enter emits LF (newline) rather than CR
/// (submit), and `encode_key` prepends ESC for Alt.
fn named_key_bytes(named: Named, ctrl: bool, shift: bool) -> Option<Vec<u8>> {
    let sequence: &[u8] = match named {
        Named::Space => {
            return Some(if ctrl { vec![0x00] } else { vec![b' '] });
        }
        Named::Enter => {
            if ctrl || shift {
                b"\n"
            } else {
                b"\r"
            }
        }
        Named::Backspace => &[0x7f],
        Named::Tab => {
            if shift {
                b"\x1b[Z"
            } else {
                b"\t"
            }
        }
        Named::Escape => &[0x1b],
        Named::Delete => b"\x1b[3~",
        Named::Insert => b"\x1b[2~",
        Named::Home => b"\x1b[H",
        Named::End => b"\x1b[F",
        Named::PageUp => b"\x1b[5~",
        Named::PageDown => b"\x1b[6~",
        Named::ArrowUp => b"\x1b[A",
        Named::ArrowDown => b"\x1b[B",
        Named::ArrowRight => b"\x1b[C",
        Named::ArrowLeft => b"\x1b[D",
        Named::F1 => b"\x1bOP",
        Named::F2 => b"\x1bOQ",
        Named::F3 => b"\x1bOR",
        Named::F4 => b"\x1bOS",
        Named::F5 => b"\x1b[15~",
        Named::F6 => b"\x1b[17~",
        Named::F7 => b"\x1b[18~",
        Named::F8 => b"\x1b[19~",
        Named::F9 => b"\x1b[20~",
        Named::F10 => b"\x1b[21~",
        Named::F11 => b"\x1b[23~",
        Named::F12 => b"\x1b[24~",
        // Modifier-only keys and unmapped named keys do not produce terminal input.
        _ => return None,
    };
    Some(sequence.to_vec())
}
