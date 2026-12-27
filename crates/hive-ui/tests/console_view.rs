//! Headless rendering and palette tests for the console canvas view.

use hive_core::SessionState;
use hive_ui::console::ConsolePane;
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
