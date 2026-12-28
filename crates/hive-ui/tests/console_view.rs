//! Headless rendering and palette tests for the console canvas view.

use hive_core::SessionState;
use hive_ui::app::Message;
use hive_ui::console::{ConsolePane, CELL_HEIGHT};
use hive_ui::views::console as console_view;
use iced::advanced::widget::Tree;
use iced::Color;
use vt100::Color as VtColor;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn rgb(color: Color) -> (u8, u8, u8) {
    let [r, g, b, _] = color.into_rgba8();
    (r, g, b)
}

#[test]
fn ansi_palette_matches_orca_cyberpunk_scarlet() {
    let expected = [
        (0x24, 0x00, 0x00),
        (0xff, 0x00, 0x4c),
        (0x00, 0xe6, 0x76),
        (0xff, 0x91, 0x00),
        (0x00, 0xc3, 0xff),
        (0xd5, 0x7b, 0xff),
        (0x00, 0xff, 0xc8),
        (0xb4, 0xba, 0xff),
        (0x67, 0x66, 0xb3),
        (0xff, 0x56, 0x80),
        (0x9d, 0xff, 0x00),
        (0xff, 0xfc, 0x58),
        (0x76, 0xc1, 0xff),
        (0xee, 0x6d, 0xff),
        (0x98, 0xe3, 0xff),
        (0xff, 0xff, 0xff),
    ];
    for (index, expected) in expected.iter().enumerate() {
        assert_eq!(
            rgb(console_view::indexed_color(index as u8)),
            *expected,
            "ANSI index {index}"
        );
    }
    assert_eq!(rgb(console_view::TERMINAL_BG), (0x10, 0x11, 0x16));
    assert_eq!(rgb(console_view::TERMINAL_FG), (0x00, 0xa2, 0xff));
    assert_eq!(rgb(console_view::TERMINAL_CURSOR), (0x9d, 0xff, 0x00));
}

#[test]
fn indexed_and_rgb_colors_resolve() {
    // 6x6x6 color cube.
    assert_eq!(rgb(console_view::indexed_color(16)), (0, 0, 0));
    assert_eq!(rgb(console_view::indexed_color(196)), (255, 0, 0));
    assert_eq!(rgb(console_view::indexed_color(231)), (255, 255, 255));
    // Grayscale ramp.
    assert_eq!(rgb(console_view::indexed_color(232)), (8, 8, 8));
    assert_eq!(rgb(console_view::indexed_color(255)), (238, 238, 238));

    let default = Color::from_rgb8(1, 2, 3);
    assert_eq!(
        console_view::resolve_color(VtColor::Default, default),
        default
    );
    assert_eq!(
        rgb(console_view::resolve_color(VtColor::Idx(1), default)),
        (0xff, 0x00, 0x4c)
    );
    assert_eq!(
        rgb(console_view::resolve_color(
            VtColor::Rgb(10, 20, 30),
            default
        )),
        (10, 20, 30)
    );
}

#[test]
fn console_view_renders_ansi_screen_headlessly() {
    let mut pane = ConsolePane::new(80, 24);
    pane.session_id = "s-1".to_owned();
    pane.attach_replay(
        3,
        b"\x1b[1;32mREADY\x1b[0m\r\n\x1b[4;34mline\x1b[0m \x1b[7minverse\x1b[0m \x1b[38;2;1;2;3mrgb\x1b[0m\r\n",
        80,
        24,
    );
    assert!(pane.screen_text().contains("READY"));
    let alive_nodes = {
        let element = console_view::view(&pane);
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(alive_nodes > 0);

    pane.set_state(SessionState::Stopped);
    let dead_nodes = {
        let element = console_view::view(&pane);
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(
        dead_nodes > alive_nodes,
        "not-alive status line must add nodes: dead={dead_nodes}, alive={alive_nodes}"
    );
}

#[test]
fn unattached_console_and_placeholder_render_hints_headlessly() {
    let pane = ConsolePane::new(80, 24);
    let disconnected = console_view::view(&pane);
    let tree = Tree::new(&disconnected);
    assert!(count_nodes(&tree) > 0);

    let placeholder = console_view::placeholder();
    let tree = Tree::new(&placeholder);
    assert!(count_nodes(&tree) > 0);
}

fn render_console(pane: &ConsolePane, size: iced::Size) -> tiny_skia::Pixmap {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    interface.draw(
        &mut renderer,
        &iced::Theme::Dark,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );

    let width = size.width as u32;
    let height = size.height as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(width as f32, height as f32),
            )],
            Color::WHITE,
        );
    }
    pixmap
}

fn count_exact_color(pixmap: &tiny_skia::Pixmap, expected: (u8, u8, u8)) -> usize {
    let (r, g, b) = expected;
    let mut count = 0;
    for y in 0..pixmap.height() {
        for x in 0..pixmap.width() {
            if let Some(pixel) = pixmap.pixel(x, y) {
                if pixel.alpha() == 255 && (pixel.red(), pixel.green(), pixel.blue()) == (r, g, b) {
                    count += 1;
                }
            }
        }
    }
    count
}

#[test]
fn cursor_is_not_drawn_while_viewing_history_and_scroll_keeps_rendering() {
    let mut pane = ConsolePane::new(20, 6);
    let mut output = String::new();
    for index in 0..20 {
        output.push_str(&format!("row-{index:02}\r\n"));
    }
    pane.attach_replay(1, output.as_bytes(), 20, 6);
    assert!(pane.scrollback_offset() == 0);
    assert!(console_view::cursor_cell(&pane).is_some());

    let size = iced::Size::new(160.0, 102.0);
    let live = render_console(&pane, size);
    // The vendored iced_tiny_skia pipeline writes pixels in BGRA channel order.
    let cursor = (0x00, 0xff, 0x9d);
    let background = (0x16, 0x11, 0x10);
    assert!(
        count_exact_color(&live, cursor) > 0,
        "live console must draw the cursor cell"
    );
    assert!(count_exact_color(&live, background) > 0);

    pane.scroll_up(3);
    assert_eq!(pane.scrollback_offset(), 3);
    assert!(console_view::cursor_cell(&pane).is_none());

    let scrolled = render_console(&pane, size);
    assert_eq!(
        count_exact_color(&scrolled, cursor),
        0,
        "cursor must stay hidden while viewing scrollback"
    );
    assert!(
        count_exact_color(&scrolled, background) > 0,
        "scrolled console must still paint the terminal surface"
    );
}

#[test]
fn wheel_delta_converts_to_scroll_lines() {
    use iced::mouse::ScrollDelta;
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Lines { x: 0.0, y: 3.0 }),
        3
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Lines { x: 0.0, y: -2.0 }),
        -2
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels {
            x: 0.0,
            y: CELL_HEIGHT * 2.0
        }),
        2
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels {
            x: 0.0,
            y: -CELL_HEIGHT
        }),
        -1
    );
    // Small touchpad pixel deltas must still scroll at least one line in their direction.
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: 2.0 }),
        1
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: -2.0 }),
        -1
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: 0.0 }),
        0
    );
}
