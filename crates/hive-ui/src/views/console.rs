//! Canvas rendering of a [`ConsolePane`]'s `vt100` screen in the Orca terminal palette.

use iced::widget::{canvas, container};
use iced::{font, mouse, Color, Element, Font, Length, Point, Rectangle, Renderer, Size, Theme};
use vt100::Color as VtColor;

use crate::app::Message;
use crate::console::{ConsolePane, CELL_HEIGHT, CELL_WIDTH};
use crate::i18n;
use crate::sessions::StatusBadge;
use crate::style;
use crate::views::{empty, status_badge};

/// Orca terminal surface background.
pub const TERMINAL_BG: Color = Color::from_rgb8(0x10, 0x11, 0x16);
/// Orca terminal default foreground.
pub const TERMINAL_FG: Color = Color::from_rgb8(0x00, 0xa2, 0xff);
/// Orca terminal cursor color.
pub const TERMINAL_CURSOR: Color = Color::from_rgb8(0x9d, 0xff, 0x00);
/// Background of a cell covered by the console mouse selection.
pub const TERMINAL_SELECTION_BG: Color = Color::from_rgb8(0x28, 0x3c, 0x5a);
/// Weight (out of 255) of [`TERMINAL_SELECTION_BG`] when tinting a cell with a specific
/// background so the selection remains visible on styled and inverse-video cells.
const SELECTION_TINT_WEIGHT: u8 = 128;
/// Font size used to draw console text, in logical pixels.
///
/// The resolved `monospace` family (JetBrains Mono on the supported desktop) is assumed to have
/// a 0.6 em character advance, so this size makes one character advance exactly [`CELL_WIDTH`]:
/// `CONSOLE_FONT_SIZE * 0.6 == CELL_WIDTH`. Drawing a run at a smaller size (for example 13.0)
/// shaped it narrower than the cell grid and made glyphs drift left of the cursor block by
/// ~0.2 px per character.
pub const CONSOLE_FONT_SIZE: f32 = 13.3333;

/// Orca cyberpunk-scarlet ANSI 0-15 palette.
pub const ANSI_PALETTE: [Color; 16] = [
    Color::from_rgb8(0x24, 0x00, 0x00), // black
    Color::from_rgb8(0xff, 0x00, 0x4c), // red
    Color::from_rgb8(0x00, 0xe6, 0x76), // green
    Color::from_rgb8(0xff, 0x91, 0x00), // yellow
    Color::from_rgb8(0x00, 0xc3, 0xff), // blue
    Color::from_rgb8(0xd5, 0x7b, 0xff), // magenta
    Color::from_rgb8(0x00, 0xff, 0xc8), // cyan
    Color::from_rgb8(0xb4, 0xba, 0xff), // white
    Color::from_rgb8(0x67, 0x66, 0xb3), // bright black
    Color::from_rgb8(0xff, 0x56, 0x80), // bright red
    Color::from_rgb8(0x9d, 0xff, 0x00), // bright green
    Color::from_rgb8(0xff, 0xfc, 0x58), // bright yellow
    Color::from_rgb8(0x76, 0xc1, 0xff), // bright blue
    Color::from_rgb8(0xee, 0x6d, 0xff), // bright magenta
    Color::from_rgb8(0x98, 0xe3, 0xff), // bright cyan
    Color::from_rgb8(0xff, 0xff, 0xff), // bright white
];

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Maps an ANSI 256-color index to an RGB color (16 palette entries, 6x6x6 cube, grayscale).
pub fn indexed_color(index: u8) -> Color {
    match index {
        0..=15 => ANSI_PALETTE[usize::from(index)],
        16..=231 => {
            let value = index - 16;
            let r = CUBE_LEVELS[usize::from(value / 36)];
            let g = CUBE_LEVELS[usize::from((value / 6) % 6)];
            let b = CUBE_LEVELS[usize::from(value % 6)];
            Color::from_rgb8(r, g, b)
        }
        _ => {
            let level = 8u8.saturating_add(10u8.saturating_mul(index - 232));
            Color::from_rgb8(level, level, level)
        }
    }
}

/// Resolves one vt100 color against the default foreground/background color.
pub fn resolve_color(color: VtColor, default: Color) -> Color {
    match color {
        VtColor::Default => default,
        VtColor::Idx(index) => indexed_color(index),
        VtColor::Rgb(r, g, b) => Color::from_rgb8(r, g, b),
    }
}

/// Mixes `base` toward `tint` by `weight` (out of 255) per RGB channel using exact integer
/// arithmetic: `(base * (255 - weight) + tint * weight + 127) / 255`, keeping `base`'s alpha.
pub fn mix_color(base: Color, tint: Color, weight: u8) -> Color {
    let [base_r, base_g, base_b, alpha] = base.into_rgba8();
    let [tint_r, tint_g, tint_b, _] = tint.into_rgba8();
    let weight = u16::from(weight);
    let inverse = 255 - weight;
    let channel = |base: u8, tint: u8| -> u8 {
        let mixed = (u16::from(base) * inverse + u16::from(tint) * weight + 127) / 255;
        u8::try_from(mixed).unwrap_or(u8::MAX)
    };
    Color::from_rgba8(
        channel(base_r, tint_r),
        channel(base_g, tint_g),
        channel(base_b, tint_b),
        f32::from(alpha) / 255.0,
    )
}

/// Selection background for a cell whose resolved background is `background`: default cells
/// use [`TERMINAL_SELECTION_BG`] directly, styled cells get a tint blended toward it so the
/// selection always differs from the same cell unselected.
fn selection_background(background: Color, default_bg: Color) -> Color {
    if background == default_bg {
        return TERMINAL_SELECTION_BG;
    }
    let mixed = mix_color(background, TERMINAL_SELECTION_BG, SELECTION_TINT_WEIGHT);
    if mixed == background {
        // A cell whose background already equals the selection colour would stay visually
        // unchanged; nudge it toward white so the highlight is still visible.
        mix_color(background, Color::WHITE, 64)
    } else {
        mixed
    }
}

/// Renders a console pane: its live terminal screen fills the available space, with a compact
/// status line below it when the session is not alive. Unattached panes show a short hint.
pub fn view<'a>(pane: &'a ConsolePane) -> Element<'a, Message> {
    if !pane.attached {
        return disconnected();
    }
    let surface = container(
        canvas(ConsoleProgram { pane })
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(0)
    .style(|_theme: &Theme| container::Style {
        background: Some(TERMINAL_BG.into()),
        ..container::Style::default()
    });
    if pane.alive {
        return surface.into();
    }
    let status = if let Some(error) = pane.last_error.as_deref().filter(|e| !e.trim().is_empty()) {
        format!("{}: {}", i18n::status_error(), error)
    } else {
        status_badge::label(StatusBadge::from_state(pane.state)).to_owned()
    };
    let line = container(
        iced::widget::text(status)
            .size(style::TEXT_MIN)
            .font(style::FONT_MONO)
            .style(terminal_text),
    )
    .width(Length::Fill)
    .padding([2, 6])
    .style(|_theme: &Theme| container::Style {
        background: Some(TERMINAL_BG.into()),
        ..container::Style::default()
    });
    iced::widget::column![surface, line]
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0)
        .into()
}

/// Renders the hint shown when a session has no attached console.
pub fn disconnected<'a>() -> Element<'a, Message> {
    hint(i18n::console_disconnected())
}

/// Primary action of the empty workspace state: label plus its message.
pub fn empty_primary() -> (&'static str, Message) {
    (i18n::new_session_label(), Message::NewSession)
}

/// Secondary action of the empty workspace state: add a project.
pub fn empty_secondary() -> (&'static str, Message) {
    (i18n::add_project(), Message::BeginAddProject)
}

/// Keyboard shortcut hints shown under the empty workspace card.
pub fn empty_hints() -> [(&'static str, &'static str); 3] {
    [
        ("Ctrl+N", i18n::new_session_label()),
        ("Ctrl+K", i18n::commands_hint()),
        ("Ctrl+P", i18n::projects_title()),
    ]
}

/// Renders the empty workspace surface (no session selected) with primary and secondary
/// actions plus keyboard shortcut hints.
pub fn placeholder<'a>() -> Element<'a, Message> {
    let (primary_label, primary_message) = empty_primary();
    let (secondary_label, secondary_message) = empty_secondary();
    let hints = empty_hints();
    empty::view(
        i18n::session_placeholder(),
        i18n::empty_no_sessions(),
        Some((primary_label, primary_message)),
        Some((secondary_label, secondary_message)),
        &hints,
    )
}

fn hint<'a>(message: &'a str) -> Element<'a, Message> {
    container(
        iced::widget::text(message)
            .size(style::TEXT_SECONDARY)
            .font(style::FONT_MONO)
            .style(terminal_text),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(8)
    .style(|_theme: &Theme| container::Style {
        background: Some(TERMINAL_BG.into()),
        ..container::Style::default()
    })
    .into()
}

fn terminal_text(_theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(TERMINAL_FG),
    }
}

/// Converts a wheel scroll delta into terminal history lines.
///
/// Positive values scroll toward older output (up), negative toward the live screen (down).
pub fn wheel_scroll_lines(delta: mouse::ScrollDelta) -> i32 {
    let lines = match delta {
        mouse::ScrollDelta::Lines { y, .. } => y.round(),
        mouse::ScrollDelta::Pixels { y, .. } => {
            let lines = (y / CELL_HEIGHT).round();
            if lines == 0.0 && y != 0.0 {
                // Touchpads emit small pixel deltas that would round to zero forever; keep
                // scrolling at least one line in the wheel direction.
                y.signum()
            } else {
                lines
            }
        }
    };
    lines as i32
}

/// Cursor cell to highlight, or `None` when hidden or while viewing history.
pub fn cursor_cell(pane: &ConsolePane) -> Option<(u16, u16)> {
    (pane.scrollback_offset() == 0 && pane.cursor_visible()).then(|| pane.cursor_position())
}

/// Maps a pointer position to a 0-based grid cell `(row, col)`, clamped to the grid.
fn cell_from_position(position: Point, bounds: Rectangle, cols: u16, rows: u16) -> (u16, u16) {
    let col = ((position.x - bounds.x) / CELL_WIDTH)
        .floor()
        .clamp(0.0, f32::from(cols.saturating_sub(1))) as u16;
    let row = ((position.y - bounds.y) / CELL_HEIGHT)
        .floor()
        .clamp(0.0, f32::from(rows.saturating_sub(1))) as u16;
    (row, col)
}

/// Canvas interaction state of the console: whether a left-button selection drag is active
/// and the last grid cell published for it.
#[derive(Default)]
struct DragState {
    dragging: bool,
    last_cell: Option<(u16, u16)>,
}

impl DragState {
    /// Ends the drag and clears the last published cell.
    fn reset(&mut self) {
        self.dragging = false;
        self.last_cell = None;
    }
}

struct ConsoleProgram<'a> {
    pane: &'a ConsolePane,
}

impl canvas::Program<Message> for ConsoleProgram<'_> {
    type State = DragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        // A lost release (focus loss, pointer leaving the canvas) must not leave the drag
        // stuck: finish the partial selection with `ConsoleSelectionEnd` so it is copied/cleared
        // consistently and the next click starts fresh.
        match event {
            canvas::Event::Window(iced::window::Event::Unfocused)
            | canvas::Event::Mouse(mouse::Event::CursorLeft) => {
                if !state.dragging {
                    return None;
                }
                state.reset();
                return Some(canvas::Action::publish(Message::ConsoleSelectionEnd));
            }
            _ => {}
        }
        let canvas::Event::Mouse(event) = event else {
            return None;
        };
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let position = cursor.position_over(bounds)?;
                if !(self.pane.attached && self.pane.alive) {
                    return None;
                }
                let cell = cell_from_position(position, bounds, self.pane.cols, self.pane.rows);
                state.dragging = true;
                state.last_cell = Some(cell);
                Some(canvas::Action::publish(Message::ConsoleSelectionStart {
                    row: cell.0,
                    col: cell.1,
                }))
            }
            mouse::Event::CursorMoved { .. } => {
                if !state.dragging {
                    return None;
                }
                let Some(position) = cursor.position() else {
                    // Without a pointer position the drag cannot continue; finish it so the
                    // widget never stays stuck in the dragging state.
                    state.reset();
                    return Some(canvas::Action::publish(Message::ConsoleSelectionEnd));
                };
                let cell = cell_from_position(position, bounds, self.pane.cols, self.pane.rows);
                if state.last_cell == Some(cell) {
                    return None;
                }
                state.last_cell = Some(cell);
                Some(canvas::Action::publish(Message::ConsoleSelectionUpdate {
                    row: cell.0,
                    col: cell.1,
                }))
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                if !state.dragging {
                    return None;
                }
                state.reset();
                Some(canvas::Action::publish(Message::ConsoleSelectionEnd))
            }
            mouse::Event::WheelScrolled { delta } => {
                let position = cursor.position_over(bounds)?;
                let lines = wheel_scroll_lines(*delta);
                if lines == 0 {
                    return None;
                }
                let mouse_reporting =
                    self.pane.screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None;
                if !mouse_reporting || !self.pane.alive {
                    // Without a live child asking for mouse reports the wheel drives the local
                    // scrollback instead, so retained history of a dead pane stays scrollable.
                    return Some(canvas::Action::publish(Message::ConsoleScroll(lines)));
                }
                let (row, col) =
                    cell_from_position(position, bounds, self.pane.cols, self.pane.rows);
                Some(canvas::Action::publish(Message::ConsoleMouseWheel {
                    col,
                    row,
                    up: lines > 0,
                }))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // The terminal keeps its own colors independent of the app light/dark theme: the
        // surrounding container paints the Orca terminal background over the whole pane, so
        // this canvas only fills cells that differ from `TERMINAL_BG` (cell background, cursor,
        // underline). A full-size fill here would repaint the entire viewport on every frame.
        let default_fg = TERMINAL_FG;
        let default_bg = TERMINAL_BG;
        let screen = self.pane.screen();
        let cols = self.pane.cols;
        let rows = self.pane.rows;
        let cursor = cursor_cell(self.pane);
        let selection = self.pane.selection();

        for row in 0..rows {
            let y = f32::from(row) * CELL_HEIGHT;
            // Background runs: fill contiguous cells whose resolved background differs from the
            // default terminal surface. `None` skips the default/transparent background.
            let mut bg_start: Option<(u16, Color)> = None;
            for col in 0..=cols {
                let bg = if col < cols {
                    let selected = selection.is_some_and(|selection| selection.contains(row, col));
                    cell_background(
                        screen.cell(row, col),
                        default_fg,
                        default_bg,
                        cursor == Some((row, col)),
                        selected,
                    )
                } else {
                    None
                };
                match (&mut bg_start, bg) {
                    (Some((_start, color)), Some(next)) if *color == next => {}
                    (Some((start, color)), next) => {
                        let len = col - *start;
                        frame.fill_rectangle(
                            Point::new(f32::from(*start) * CELL_WIDTH, y),
                            Size::new(f32::from(len) * CELL_WIDTH, CELL_HEIGHT),
                            *color,
                        );
                        bg_start = next.map(|color| (col, color));
                    }
                    (None, Some(next)) => bg_start = Some((col, next)),
                    (None, None) => {}
                }
            }

            for run in collect_text_runs(screen, row, cols, default_fg, default_bg, cursor) {
                draw_text_run(&mut frame, &run, row);
            }
        }

        vec![frame.into_geometry()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TextStyle {
    fg: Color,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct TextRun {
    start_col: u16,
    cols: u16,
    text: String,
    style: TextStyle,
    wide: bool,
}

fn collect_text_runs(
    screen: &vt100::Screen,
    row: u16,
    cols: u16,
    default_fg: Color,
    default_bg: Color,
    cursor: Option<(u16, u16)>,
) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut current: Option<TextRun> = None;
    let mut col = 0u16;
    while col < cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            col += 1;
            continue;
        }
        let style = cell_text_style(
            Some(cell),
            default_fg,
            default_bg,
            cursor == Some((row, col)),
        );
        if cell.is_wide() {
            if let Some(run) = current.take() {
                push_trimmed_run(&mut runs, run);
            }
            let span = if col + 1 < cols { 2 } else { 1 };
            runs.push(TextRun {
                start_col: col,
                cols: span,
                text: cell_contents(Some(cell)),
                style,
                wide: true,
            });
            col = col.saturating_add(span);
            continue;
        }
        let contents = cell_contents(Some(cell));
        if let Some(run) = current.as_mut() {
            if run.style == style && run.start_col + run.cols == col {
                run.text.push_str(&contents);
                run.cols += 1;
                col += 1;
                continue;
            }
            if let Some(run) = current.take() {
                push_trimmed_run(&mut runs, run);
            }
        }
        current = Some(TextRun {
            start_col: col,
            cols: 1,
            text: contents,
            style,
            wide: false,
        });
        col += 1;
    }
    if let Some(run) = current.take() {
        push_trimmed_run(&mut runs, run);
    }
    runs
}

/// Pushes a finished run, dropping invisible trailing space cells.
///
/// A terminal row is padded with spaces up to `cols`, so without this almost
/// every row emitted a text run containing mostly empty space glyphs. Inner
/// spaces stay (they position later words), and underlined runs keep trailing
/// spaces because blank underlined cells paint a visible underline in
/// `draw_text_run`.
fn push_trimmed_run(runs: &mut Vec<TextRun>, mut run: TextRun) {
    if run.wide || run.style.underline {
        runs.push(run);
        return;
    }
    let trimmed = run.text.trim_end_matches(' ');
    let removed = run.text.len() - trimmed.len();
    if removed == 0 {
        runs.push(run);
        return;
    }
    run.text.truncate(trimmed.len());
    run.cols = run.cols.saturating_sub(removed as u16);
    if run.cols > 0 && !run.text.is_empty() {
        runs.push(run);
    }
}

fn cell_contents(cell: Option<&vt100::Cell>) -> String {
    match cell {
        Some(cell) if !cell.contents().is_empty() => cell.contents().to_owned(),
        _ => " ".to_owned(),
    }
}

fn cell_background(
    cell: Option<&vt100::Cell>,
    default_fg: Color,
    default_bg: Color,
    cursor_cell: bool,
    selected: bool,
) -> Option<Color> {
    if cursor_cell {
        return Some(TERMINAL_CURSOR);
    }
    let specific = cell.and_then(|cell| {
        if cell.inverse() {
            let color = resolve_color(cell.fgcolor(), default_fg);
            (color != default_bg).then_some(color)
        } else {
            let raw = cell.bgcolor();
            if raw == VtColor::Default {
                None
            } else {
                let color = resolve_color(raw, default_bg);
                (color != default_bg).then_some(color)
            }
        }
    });
    if selected {
        let background = specific.unwrap_or(default_bg);
        return Some(selection_background(background, default_bg));
    }
    specific
}

fn cell_text_style(
    cell: Option<&vt100::Cell>,
    default_fg: Color,
    default_bg: Color,
    cursor_cell: bool,
) -> TextStyle {
    let Some(cell) = cell else {
        return TextStyle {
            fg: default_fg,
            bold: false,
            italic: false,
            underline: false,
        };
    };
    let mut fg = resolve_color(cell.fgcolor(), default_fg);
    if cell.inverse() {
        fg = resolve_color(cell.bgcolor(), default_bg);
    }
    if cursor_cell {
        fg = TERMINAL_BG;
    }
    TextStyle {
        fg,
        bold: cell.bold(),
        italic: cell.italic(),
        underline: cell.underline(),
    }
}

fn draw_text_run(frame: &mut canvas::Frame, run: &TextRun, row: u16) {
    let x = f32::from(run.start_col) * CELL_WIDTH;
    let y = f32::from(row) * CELL_HEIGHT;
    let font = Font {
        weight: if run.style.bold {
            font::Weight::Bold
        } else {
            font::Weight::Normal
        },
        style: if run.style.italic {
            font::Style::Italic
        } else {
            font::Style::Normal
        },
        ..Font::MONOSPACE
    };
    let max_width = if run.wide {
        f32::from(run.cols) * CELL_WIDTH
    } else {
        f32::INFINITY
    };
    frame.fill_text(canvas::Text {
        content: run.text.clone(),
        position: Point::new(x, y),
        max_width,
        color: run.style.fg,
        size: iced::Pixels(CONSOLE_FONT_SIZE),
        font,
        ..canvas::Text::default()
    });
    if run.style.underline {
        let cells = f32::from(run.cols).max(1.0);
        frame.fill_rectangle(
            Point::new(x, y + CELL_HEIGHT - 2.0),
            Size::new(cells * CELL_WIDTH, 1.0),
            run.style.fg,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU16;

    #[test]
    fn wide_glyph_runs_skip_continuation_and_advance_two_cells() {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(1).expect("rows"),
            NonZeroU16::new(8).expect("cols"),
            0,
        );
        parser.process("A界B".as_bytes());
        let runs = collect_text_runs(parser.screen(), 0, 8, Color::WHITE, Color::BLACK, None);
        assert_eq!(runs[0].start_col, 0);
        assert_eq!(runs[0].text, "A");
        assert!(!runs[0].wide);
        assert_eq!(runs[1].start_col, 1);
        assert_eq!(runs[1].cols, 2);
        assert!(runs[1].wide);
        assert_eq!(runs[1].text, "界");
        assert_eq!(runs[2].start_col, 3);
        assert!(!runs[2].wide);
        assert!(runs[2].text.starts_with('B'));
        assert_eq!(runs[2].text.trim_end(), "B");
        assert!(!runs[1].text.contains(' '), "wide run = {:?}", runs[1]);
    }

    #[test]
    fn wheel_over_canvas_publishes_console_scroll() {
        let pane = ConsolePane::new(40, 10);
        let program = ConsoleProgram { pane: &pane };
        let mut state = DragState::default();
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(320.0, 170.0));
        let wheel = |y: f32| {
            canvas::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y },
            })
        };

        let inside = mouse::Cursor::Available(Point::new(10.0, 10.0));
        let action =
            canvas::Program::<Message>::update(&program, &mut state, &wheel(3.0), bounds, inside)
                .expect("wheel over canvas publishes a message");
        let (message, _, _) = action.into_inner();
        assert!(matches!(message, Some(Message::ConsoleScroll(3))));

        let pixels = canvas::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels {
                x: 0.0,
                y: -CELL_HEIGHT * 2.0,
            },
        });
        let action =
            canvas::Program::<Message>::update(&program, &mut state, &pixels, bounds, inside)
                .expect("pixel wheel over canvas publishes a message");
        let (message, _, _) = action.into_inner();
        assert!(matches!(message, Some(Message::ConsoleScroll(-2))));

        let outside = mouse::Cursor::Available(Point::new(999.0, 999.0));
        assert!(canvas::Program::<Message>::update(
            &program,
            &mut state,
            &wheel(1.0),
            bounds,
            outside,
        )
        .is_none());
        assert!(canvas::Program::<Message>::update(
            &program,
            &mut state,
            &wheel(0.0),
            bounds,
            inside,
        )
        .is_none());
    }

    #[test]
    fn collect_text_runs_trims_trailing_spaces_but_keeps_inner_and_underlined() {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(1).expect("rows"),
            NonZeroU16::new(12).expect("cols"),
            0,
        );
        parser.process(b"a b   ");
        let runs = collect_text_runs(parser.screen(), 0, 12, TERMINAL_FG, TERMINAL_BG, None);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a b");
        assert_eq!(runs[0].cols, 3);

        let mut blank = vt100::Parser::new(
            NonZeroU16::new(1).expect("rows"),
            NonZeroU16::new(8).expect("cols"),
            0,
        );
        blank.process(b"        ");
        let runs = collect_text_runs(blank.screen(), 0, 8, TERMINAL_FG, TERMINAL_BG, None);
        assert!(
            runs.is_empty(),
            "all-space row must not emit text runs: {runs:?}"
        );

        // Underlined blank cells paint a visible underline, so keep their spaces.
        let mut underlined = vt100::Parser::new(
            NonZeroU16::new(1).expect("rows"),
            NonZeroU16::new(6).expect("cols"),
            0,
        );
        underlined.process(b"\x1b[4mhi   ");
        let runs = collect_text_runs(underlined.screen(), 0, 6, TERMINAL_FG, TERMINAL_BG, None);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "hi   ");
        assert_eq!(runs[0].cols, 5);
    }

    #[test]
    fn default_cells_use_orca_terminal_colors() {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(1).expect("rows"),
            NonZeroU16::new(4).expect("cols"),
            0,
        );
        parser.process(b"hi");
        let screen = parser.screen();
        let cell = screen.cell(0, 0).expect("cell");
        assert_eq!(
            cell_text_style(Some(cell), TERMINAL_FG, TERMINAL_BG, false).fg,
            TERMINAL_FG
        );
        assert_eq!(
            cell_background(Some(cell), TERMINAL_FG, TERMINAL_BG, false, false),
            None
        );
        // Missing cells and default background leave the pre-filled terminal surface visible.
        assert_eq!(
            cell_background(None, TERMINAL_FG, TERMINAL_BG, false, false),
            None
        );
        assert_eq!(
            cell_text_style(None, TERMINAL_FG, TERMINAL_BG, false).fg,
            TERMINAL_FG
        );
        // The cursor cell uses the lime cursor background and a dark glyph.
        assert_eq!(
            cell_background(Some(cell), TERMINAL_FG, TERMINAL_BG, true, false),
            Some(TERMINAL_CURSOR)
        );
        // A selected default cell paints the selection background; cursor still wins.
        assert_eq!(
            cell_background(Some(cell), TERMINAL_FG, TERMINAL_BG, false, true),
            Some(TERMINAL_SELECTION_BG)
        );
        assert_eq!(
            cell_background(Some(cell), TERMINAL_FG, TERMINAL_BG, true, true),
            Some(TERMINAL_CURSOR)
        );
        assert_eq!(
            cell_text_style(Some(cell), TERMINAL_FG, TERMINAL_BG, true).fg,
            TERMINAL_BG
        );
        // Default fg resolves to the terminal foreground, not the app theme fg.
        let runs = collect_text_runs(screen, 0, 4, TERMINAL_FG, TERMINAL_BG, None);
        assert_eq!(runs[0].style.fg, TERMINAL_FG);
    }

    #[test]
    fn console_font_size_assumes_zero_point_six_em_cell_advance() {
        let assumed = CONSOLE_FONT_SIZE * 0.6;
        assert!(
            (assumed - CELL_WIDTH).abs() <= 1e-3,
            "CONSOLE_FONT_SIZE * 0.6 must match CELL_WIDTH within 1e-3: {assumed} vs {CELL_WIDTH}"
        );
    }

    #[test]
    fn mix_color_blends_channels_with_exact_integer_arithmetic() {
        let base = Color::from_rgb8(0, 100, 200);
        let tint = Color::from_rgb8(255, 0, 100);
        let mixed = mix_color(base, tint, 128);
        assert_eq!(mixed.into_rgba8(), [128, 50, 150, 255]);
    }
}
