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
        }
    }

    /// Applies a `sessions.terminal` snapshot: recreates the parser at the reported size, feeds
    /// the replay ring and resets the sequence watermark.
    pub fn attach_replay(&mut self, seq: u64, bytes: &[u8], cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.parser = vt100::Parser::new(nonzero(rows), nonzero(cols), SCROLLBACK_LINES);
        self.parser.process(bytes);
        self.scroll_to_bottom();
        self.last_seq = seq;
        self.attached = true;
        self.alive = true;
    }

    /// Feeds one live output chunk unless it is not newer than `last_seq`.
    ///
    /// Returns `true` when bytes were applied.
    pub fn feed(&mut self, seq: u64, bytes: &[u8]) -> bool {
        if seq <= self.last_seq {
            return false;
        }
        let viewing = self.scrollback_offset();
        self.parser.process(bytes);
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

    /// Resizes the terminal emulator when the size actually changed.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            self.scroll_to_bottom();
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.parser.set_size(nonzero(rows), nonzero(cols));
        self.scroll_to_bottom();
    }

    /// Marks a console detached (for example after losing the daemon connection).
    pub fn detach(&mut self) {
        self.attached = false;
        self.alive = false;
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
