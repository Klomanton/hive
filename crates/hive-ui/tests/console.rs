//! Unit tests for the console pane view-model: replay/feed dedupe, resize, key encoding and
//! grid-size calculation.

use hive_core::SessionState;
use hive_ui::console::{
    encode_key, encode_mouse_wheel, grid_size, ConsolePane, Selection, CELL_HEIGHT, CELL_WIDTH,
    MAX_COLS, MAX_ROWS, MIN_COLS, MIN_ROWS, MOUSE_WHEEL_DOWN, MOUSE_WHEEL_UP, SCROLLBACK_LINES,
};
use std::num::NonZeroU16;

use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

fn pressed(key: Key, text: Option<&str>, modifiers: Modifiers) -> KeyEvent {
    KeyEvent::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(Code::KeyA),
        location: Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    }
}

fn character(value: &str, text: Option<&str>, modifiers: Modifiers) -> KeyEvent {
    pressed(Key::Character(value.into()), text, modifiers)
}

fn named(value: Named, modifiers: Modifiers) -> KeyEvent {
    pressed(Key::Named(value), None, modifiers)
}

fn encoded(event: &KeyEvent, modifiers: Modifiers) -> Option<Vec<u8>> {
    encode_key(event, modifiers)
}

#[test]
fn console_pane_replay_feed_dedupe_and_resize() {
    let mut pane = ConsolePane::new(40, 10);
    assert!(!pane.attached);
    assert!(!pane.alive);

    pane.attach_replay(5, b"hello", 40, 10);
    assert!(pane.attached);
    assert!(pane.alive);
    assert_eq!(pane.last_seq, 5);
    assert!(pane.screen_text().contains("hello"));

    // Same or older sequence numbers are ignored.
    assert!(!pane.feed(5, b" duplicate"));
    assert!(!pane.feed(4, b" stale"));
    assert_eq!(pane.screen_text().trim_end(), "hello");

    assert!(pane.feed(6, b" world"));
    assert_eq!(pane.screen_text().trim_end(), "hello world");
    assert_eq!(pane.last_seq, 6);

    // A fresh replay resets the screen and the sequence watermark.
    pane.attach_replay(10, b"\x1b[32mfresh\x1b[0m", 50, 12);
    assert_eq!(pane.last_seq, 10);
    assert_eq!(pane.cols, 50);
    assert_eq!(pane.rows, 12);
    let text = pane.screen_text();
    assert!(text.contains("fresh"));
    assert!(!text.contains("hello"));

    pane.resize(30, 8);
    assert_eq!(pane.cols, 30);
    assert_eq!(pane.rows, 8);
    let (rows, cols) = pane.screen().size();
    assert_eq!(rows.get(), 8);
    assert_eq!(cols.get(), 30);

    pane.set_state(SessionState::Stopped);
    assert!(!pane.alive);
    pane.detach();
    assert!(!pane.attached);
}

#[test]
fn encode_key_maps_printable_and_unicode_text() {
    let none = Modifiers::empty();
    assert_eq!(
        encoded(&character("a", Some("a"), none), none),
        Some(b"a".to_vec())
    );
    assert_eq!(
        encoded(
            &character("a", Some("A"), Modifiers::SHIFT),
            Modifiers::SHIFT
        ),
        Some(b"A".to_vec())
    );
    assert_eq!(
        encoded(&character("é", Some("é"), none), none),
        Some("é".as_bytes().to_vec())
    );
    // Character without explicit text still forwards the character itself.
    assert_eq!(
        encoded(&character("x", None, none), none),
        Some(b"x".to_vec())
    );
    // Super/Logo shortcuts are not forwarded to the terminal.
    assert_eq!(
        encoded(&character("a", Some("a"), Modifiers::LOGO), Modifiers::LOGO),
        None
    );
}

#[test]
fn encode_key_maps_ctrl_and_alt_combinations() {
    let ctrl = Modifiers::CTRL;
    for (letter, byte) in [('a', 0x01u8), ('c', 0x03), ('z', 0x1a)] {
        let event = character(&letter.to_string(), None, ctrl);
        assert_eq!(encoded(&event, ctrl), Some(vec![byte]), "ctrl+{letter}");
    }
    // Uppercase character with Ctrl still yields the lowercase control byte.
    let upper = character("A", None, ctrl | Modifiers::SHIFT);
    assert_eq!(encoded(&upper, ctrl | Modifiers::SHIFT), Some(vec![0x01]));

    let ctrl_cases = [
        ("@", 0x00u8),
        (" ", 0x00),
        ("[", 0x1b),
        ("\\", 0x1c),
        ("]", 0x1d),
        ("^", 0x1e),
        ("_", 0x1f),
    ];
    for (character_value, byte) in ctrl_cases {
        let event = character(character_value, None, ctrl);
        assert_eq!(
            encoded(&event, ctrl),
            Some(vec![byte]),
            "ctrl+{character_value:?}"
        );
    }

    let space = named(Named::Space, ctrl);
    assert_eq!(encoded(&space, ctrl), Some(vec![0x00]));

    let alt = Modifiers::ALT;
    let alt_a = character("a", Some("a"), alt);
    assert_eq!(encoded(&alt_a, alt), Some(b"\x1ba".to_vec()));
    let alt_enter = named(Named::Enter, alt);
    assert_eq!(encoded(&alt_enter, alt), Some(b"\x1b\r".to_vec()));
    let alt_ctrl_enter = named(Named::Enter, alt | ctrl);
    assert_eq!(
        encoded(&alt_ctrl_enter, alt | ctrl),
        Some(b"\x1b\n".to_vec())
    );
}

#[test]
fn encode_key_maps_named_editing_and_navigation_keys() {
    let none = Modifiers::empty();
    let shift = Modifiers::SHIFT;
    let cases: &[(Named, Modifiers, &[u8])] = &[
        (Named::Enter, none, b"\r"),
        (Named::Enter, Modifiers::CTRL, b"\n"),
        (Named::Enter, Modifiers::SHIFT, b"\n"),
        (Named::Enter, Modifiers::CTRL | Modifiers::SHIFT, b"\n"),
        (Named::Backspace, none, &[0x7f]),
        (Named::Tab, none, b"\t"),
        (Named::Tab, shift, b"\x1b[Z"),
        (Named::Escape, none, &[0x1b]),
        (Named::Delete, none, b"\x1b[3~"),
        (Named::Insert, none, b"\x1b[2~"),
        (Named::Home, none, b"\x1b[H"),
        (Named::End, none, b"\x1b[F"),
        (Named::PageUp, none, b"\x1b[5~"),
        (Named::PageDown, none, b"\x1b[6~"),
        (Named::ArrowUp, none, b"\x1b[A"),
        (Named::ArrowDown, none, b"\x1b[B"),
        (Named::ArrowRight, none, b"\x1b[C"),
        (Named::ArrowLeft, none, b"\x1b[D"),
    ];
    for (key, modifiers, expected) in cases {
        let event = named(*key, *modifiers);
        assert_eq!(
            encoded(&event, *modifiers),
            Some(expected.to_vec()),
            "{key:?} with {modifiers:?}"
        );
    }
}

#[test]
fn encode_key_maps_function_keys_f1_to_f12() {
    let none = Modifiers::empty();
    let cases: &[(Named, &[u8])] = &[
        (Named::F1, b"\x1bOP"),
        (Named::F2, b"\x1bOQ"),
        (Named::F3, b"\x1bOR"),
        (Named::F4, b"\x1bOS"),
        (Named::F5, b"\x1b[15~"),
        (Named::F6, b"\x1b[17~"),
        (Named::F7, b"\x1b[18~"),
        (Named::F8, b"\x1b[19~"),
        (Named::F9, b"\x1b[20~"),
        (Named::F10, b"\x1b[21~"),
        (Named::F11, b"\x1b[23~"),
        (Named::F12, b"\x1b[24~"),
    ];
    for (key, expected) in cases {
        let event = named(*key, none);
        assert_eq!(encoded(&event, none), Some(expected.to_vec()), "{key:?}");
    }
}

#[test]
fn encode_key_ignores_releases_modified_events_and_modifier_keys() {
    let none = Modifiers::empty();
    let released = KeyEvent::KeyReleased {
        key: Key::Character("a".into()),
        modified_key: Key::Character("a".into()),
        physical_key: Physical::Code(Code::KeyA),
        location: Location::Standard,
        modifiers: none,
    };
    assert_eq!(encoded(&released, none), None);
    assert_eq!(
        encoded(&KeyEvent::ModifiersChanged(Modifiers::CTRL), none),
        None
    );
    for named_key in [
        Named::Control,
        Named::Shift,
        Named::Alt,
        Named::Super,
        Named::Meta,
    ] {
        let event = named(named_key, none);
        assert_eq!(encoded(&event, none), None, "{named_key:?}");
    }
    // Event modifiers are used when the explicit argument is empty.
    let ctrl_a = character("a", None, Modifiers::CTRL);
    assert_eq!(encoded(&ctrl_a, none), Some(vec![0x01]));
}

#[test]
fn grid_size_uses_cell_metrics_and_clamps() {
    assert_eq!(grid_size(0.0, 0.0), (MIN_COLS, MIN_ROWS));
    assert_eq!(grid_size(-100.0, f32::NAN), (MIN_COLS, MIN_ROWS));
    assert_eq!(grid_size(100_000.0, 100_000.0), (MAX_COLS, MAX_ROWS));

    assert_eq!(grid_size(CELL_WIDTH * 80.0, CELL_HEIGHT * 24.0), (80, 24));
    assert_eq!(grid_size(CELL_WIDTH * 80.5, CELL_HEIGHT * 24.9), (80, 24));
    assert_eq!(grid_size(160.0, 170.0), (20, 10));
}

fn filled_console(rows: u16, lines: usize) -> ConsolePane {
    let mut pane = ConsolePane::new(20, rows);
    let mut output = String::new();
    for index in 0..lines {
        output.push_str(&format!("line-{index:03}\r\n"));
    }
    pane.attach_replay(1, output.as_bytes(), 20, rows);
    pane
}

#[test]
fn scrollback_moves_through_history_and_clamps() {
    let mut pane = filled_console(5, 20);
    let live = pane.screen_text();
    let history = pane.screen().scrollback_len();
    assert!(history > 0, "expected scrollback history");
    assert_eq!(pane.scrollback_offset(), 0);

    pane.scroll_up(2);
    assert_eq!(pane.scrollback_offset(), 2);
    let scrolled = pane.screen_text();
    assert_ne!(scrolled, live);
    assert!(scrolled.contains("line-"));

    pane.scroll_down(1);
    assert_eq!(pane.scrollback_offset(), 1);
    pane.scroll_down(99);
    assert_eq!(pane.scrollback_offset(), 0);
    assert_eq!(pane.screen_text(), live);

    // Clamp at the oldest history line.
    pane.scroll_up(usize::MAX);
    assert_eq!(pane.scrollback_offset(), history);
    pane.scroll_up(5);
    assert_eq!(pane.scrollback_offset(), history);

    pane.scroll_to_bottom();
    assert_eq!(pane.scrollback_offset(), 0);
    pane.scroll_to_top();
    assert_eq!(pane.scrollback_offset(), history);

    pane.scroll_to_bottom();
    pane.scroll_page_up();
    assert_eq!(
        pane.scrollback_offset(),
        usize::from(pane.rows).min(history)
    );
    pane.scroll_page_down();
    assert_eq!(pane.scrollback_offset(), 0);
}

#[test]
fn attach_replay_and_resize_reset_scrollback() {
    let mut pane = filled_console(5, 20);
    pane.scroll_up(3);
    assert_eq!(pane.scrollback_offset(), 3);

    let mut replay = String::new();
    for index in 0..10 {
        replay.push_str(&format!("replay-{index:03}\r\n"));
    }
    pane.attach_replay(2, replay.as_bytes(), 20, 5);
    assert_eq!(pane.scrollback_offset(), 0);

    pane.scroll_up(2);
    assert_eq!(pane.scrollback_offset(), 2);
    pane.resize(24, 5);
    assert_eq!(pane.scrollback_offset(), 0);

    // Even a same-size resize resets the scroll position.
    pane.scroll_up(2);
    assert_eq!(pane.scrollback_offset(), 2);
    pane.resize(24, 5);
    assert_eq!(pane.scrollback_offset(), 0);
}

#[test]
fn feed_keeps_scrolled_history_anchored() {
    let mut pane = filled_console(5, 25);
    pane.scroll_up(4);
    let viewed = pane.screen_text();
    let offset_before = pane.scrollback_offset();
    let len_before = pane.screen().scrollback_len();
    assert!(offset_before > 0);

    assert!(pane.feed(2, b"new output line\r\n"));
    let len_after = pane.screen().scrollback_len();
    assert!(len_after > len_before);
    assert_eq!(
        pane.scrollback_offset(),
        offset_before + (len_after - len_before)
    );
    assert_eq!(pane.screen_text(), viewed);

    // While at the live bottom, new output keeps the view at offset zero.
    pane.scroll_to_bottom();
    assert!(pane.feed(3, b"another line\r\n"));
    assert_eq!(pane.scrollback_offset(), 0);
    assert!(pane.screen_text().contains("another line"));
}

#[test]
fn scrollback_is_capped_at_configured_capacity() {
    let mut pane = ConsolePane::new(10, 3);
    let mut output = String::new();
    for index in 0..(SCROLLBACK_LINES + 50) {
        output.push_str(&format!("{index}\r\n"));
    }
    pane.attach_replay(1, output.as_bytes(), 10, 3);
    assert_eq!(pane.screen().scrollback_capacity(), SCROLLBACK_LINES);
    assert_eq!(pane.screen().scrollback_len(), SCROLLBACK_LINES);
}

#[test]
fn feed_keeps_history_anchored_when_scrollback_is_at_capacity() {
    let mut pane = filled_console(5, SCROLLBACK_LINES + 25);
    assert_eq!(pane.screen().scrollback_len(), SCROLLBACK_LINES);
    pane.scroll_up(4);
    let offset_before = pane.scrollback_offset();
    let viewed = pane.screen_text();
    let top_before = viewed.lines().next().map(str::to_owned);
    assert!(offset_before > 0);
    assert!(top_before.is_some());

    // At full capacity the scrollback length does not grow, but new output still pushes one
    // history row out; the viewed content must stay anchored instead of drifting by a line.
    assert!(pane.feed(2, b"new output line\r\n"));
    assert_eq!(pane.screen().scrollback_len(), SCROLLBACK_LINES);
    assert_eq!(pane.scrollback_offset(), offset_before + 1);
    assert_eq!(pane.screen_text(), viewed);
    assert_eq!(
        pane.screen_text().lines().next().map(str::to_owned),
        top_before
    );

    // Multiple lines in one chunk shift the anchor by the same count.
    assert!(pane.feed(3, b"two\r\nmore\r\n"));
    assert_eq!(pane.screen().scrollback_len(), SCROLLBACK_LINES);
    assert_eq!(pane.scrollback_offset(), offset_before + 3);
    assert_eq!(pane.screen_text(), viewed);
}

#[test]
fn alternate_screen_disables_scrollback() {
    let mut pane = filled_console(5, 20);
    assert!(pane.screen().scrollback_len() > 0);
    pane.scroll_up(2);
    assert_eq!(pane.scrollback_offset(), 2);

    assert!(pane.feed(2, b"\x1b[?1049h"));
    assert!(pane.screen().alternate_screen());
    assert_eq!(pane.scrollback_offset(), 0);

    pane.scroll_up(5);
    assert_eq!(pane.scrollback_offset(), 0);
    pane.scroll_page_up();
    assert_eq!(pane.scrollback_offset(), 0);
    pane.scroll_to_top();
    assert_eq!(pane.scrollback_offset(), 0);
    pane.scroll_to_bottom();
    assert_eq!(pane.scrollback_offset(), 0);

    assert!(pane.feed(3, b"alt line\r\n"));
    assert_eq!(pane.scrollback_offset(), 0);

    assert!(pane.feed(4, b"\x1b[?1049l"));
    assert!(!pane.screen().alternate_screen());
    assert_eq!(pane.scrollback_offset(), 0);
    // Normal history remains scrollable after leaving the alternate screen.
    pane.scroll_up(1);
    assert_eq!(pane.scrollback_offset(), 1);
}

fn mouse_parser(rows: u16, cols: u16, setup: &[u8]) -> vt100::Parser {
    let mut parser = vt100::Parser::new(
        NonZeroU16::new(rows).unwrap(),
        NonZeroU16::new(cols).unwrap(),
        SCROLLBACK_LINES,
    );
    parser.process(setup);
    parser
}

#[test]
fn encode_mouse_wheel_sgr_reports_wheel_up_and_down() {
    assert_eq!(MOUSE_WHEEL_UP, 64);
    assert_eq!(MOUSE_WHEEL_DOWN, 65);
    let parser = mouse_parser(24, 80, b"\x1b[?1000h\x1b[?1006h");
    let screen = parser.screen();
    assert_eq!(
        screen.mouse_protocol_encoding(),
        vt100::MouseProtocolEncoding::Sgr
    );
    assert_eq!(
        encode_mouse_wheel(screen, 0, 0, true),
        Some(b"\x1b[<64;1;1M".to_vec())
    );
    assert_eq!(
        encode_mouse_wheel(screen, 9, 4, false),
        Some(b"\x1b[<65;10;5M".to_vec())
    );
}

#[test]
fn encode_mouse_wheel_default_encoding_is_x10_style() {
    let parser = mouse_parser(24, 80, b"\x1b[?1000h");
    let screen = parser.screen();
    assert_eq!(
        screen.mouse_protocol_encoding(),
        vt100::MouseProtocolEncoding::Default
    );
    assert_eq!(
        encode_mouse_wheel(screen, 0, 0, true),
        Some(vec![0x1b, b'[', b'M', 64 + 32, 1 + 32, 1 + 32])
    );
    assert_eq!(
        encode_mouse_wheel(screen, 9, 4, false),
        Some(vec![0x1b, b'[', b'M', 65 + 32, 10 + 32, 5 + 32])
    );
}

#[test]
fn encode_mouse_wheel_utf8_encoding_uses_utf8_chars() {
    let parser = mouse_parser(24, 200, b"\x1b[?1000h\x1b[?1005h");
    let screen = parser.screen();
    assert_eq!(
        screen.mouse_protocol_encoding(),
        vt100::MouseProtocolEncoding::Utf8
    );
    // col 150 -> x = 151 -> 183 = U+00B7, which takes two UTF-8 bytes.
    let expected = {
        let mut bytes = b"\x1b[M".to_vec();
        bytes.push((64 + 32) as u8);
        bytes.extend_from_slice("\u{00b7}".as_bytes());
        bytes.push((1 + 32) as u8);
        bytes
    };
    assert_eq!(encode_mouse_wheel(screen, 150, 0, true), Some(expected));

    // Small coordinates stay single-byte and match the default layout.
    assert_eq!(
        encode_mouse_wheel(screen, 9, 4, false),
        Some(b"\x1b[Ma*%".to_vec())
    );
}

#[test]
fn encode_mouse_wheel_returns_none_without_mouse_mode() {
    let parser = mouse_parser(24, 80, b"");
    let screen = parser.screen();
    assert_eq!(screen.mouse_protocol_mode(), vt100::MouseProtocolMode::None);
    assert_eq!(encode_mouse_wheel(screen, 0, 0, true), None);
    assert_eq!(encode_mouse_wheel(screen, 5, 7, false), None);
}

#[test]
fn encode_mouse_wheel_clamps_out_of_grid_coordinates() {
    let sgr = mouse_parser(24, 80, b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(
        encode_mouse_wheel(sgr.screen(), 500, 500, true),
        Some(b"\x1b[<64;80;24M".to_vec())
    );

    let default = mouse_parser(24, 80, b"\x1b[?1000h");
    assert_eq!(
        encode_mouse_wheel(default.screen(), u16::MAX, u16::MAX, false),
        Some(vec![0x1b, b'[', b'M', 65 + 32, 80 + 32, 24 + 32])
    );
}

#[test]
fn encode_mouse_wheel_works_on_alternate_screen() {
    let mut pane = ConsolePane::new(80, 24);
    pane.attach_replay(1, b"\x1b[?1049h\x1b[?1000h\x1b[?1006h", 80, 24);
    assert!(pane.screen().alternate_screen());
    assert_eq!(pane.scrollback_offset(), 0);
    assert_eq!(
        encode_mouse_wheel(pane.screen(), 3, 2, true),
        Some(b"\x1b[<64;4;3M".to_vec())
    );
    assert_eq!(
        encode_mouse_wheel(pane.screen(), 3, 2, false),
        Some(b"\x1b[<65;4;3M".to_vec())
    );
}

fn text_pane(cols: u16, rows: u16, bytes: &[u8]) -> ConsolePane {
    let mut pane = ConsolePane::new(cols, rows);
    pane.attach_replay(1, bytes, cols, rows);
    pane
}

#[test]
fn selection_single_row_returns_selected_cells() {
    let mut pane = text_pane(20, 5, b"hello world");
    pane.begin_selection(0, 0);
    assert_eq!(
        pane.selection(),
        Some(Selection {
            anchor: (0, 0),
            focus: (0, 0),
        })
    );
    pane.update_selection(0, 4);
    assert_eq!(pane.selection_text().as_deref(), Some("hello"));
}

#[test]
fn selection_multi_row_includes_newline() {
    let mut pane = text_pane(20, 5, b"alpha\r\nbeta\r\ngamma");
    pane.begin_selection(0, 1);
    pane.update_selection(1, 2);
    assert_eq!(pane.selection_text().as_deref(), Some("lpha\nbet"));
}

#[test]
fn selection_of_wrapped_line_has_no_extra_newline() {
    let mut pane = text_pane(10, 4, b"abcdefghijklmno");
    assert!(pane.screen().contents().contains("klmno"));
    pane.begin_selection(0, 0);
    pane.update_selection(1, 4);
    assert_eq!(pane.selection_text().as_deref(), Some("abcdefghijklmno"));
}

#[test]
fn selection_reversed_drag_normalizes() {
    let mut pane = text_pane(20, 5, b"alpha\r\nbeta\r\ngamma");
    pane.begin_selection(1, 2);
    pane.update_selection(0, 1);
    let selection = pane.selection().expect("selection");
    assert_eq!(selection.anchor, (1, 2));
    assert_eq!(selection.focus, (0, 1));
    assert_eq!(selection.normalized(), ((0, 1), (1, 2)));
    assert_eq!(pane.selection_text().as_deref(), Some("lpha\nbet"));
}

#[test]
fn selection_single_cell_click_returns_none() {
    let mut pane = text_pane(20, 5, b"hello");
    pane.begin_selection(0, 2);
    assert_eq!(
        pane.selection_text(),
        None,
        "anchor == focus has no text to copy"
    );
    // Updating focus without a selection is a no-op.
    let mut empty = ConsolePane::new(20, 5);
    empty.update_selection(1, 1);
    assert_eq!(empty.selection(), None);
    empty.clear_selection();
    assert_eq!(empty.selection(), None);
    // Updating the focus to the same cell keeps it a single-cell click.
    pane.clear_selection();
    pane.begin_selection(0, 2);
    pane.update_selection(0, 2);
    assert_eq!(pane.selection_text(), None);
}

#[test]
fn selection_of_whitespace_cells_is_copied() {
    // Blank gap between two words is non-empty whitespace and must be copied.
    let mut pane = text_pane(20, 5, b"a   b");
    pane.begin_selection(0, 1);
    pane.update_selection(0, 3);
    assert_eq!(pane.selection_text().as_deref(), Some("   "));

    // A selection of untouched cells has no cell contents in vt100 and stays empty.
    let mut pane = text_pane(20, 5, b"hello");
    pane.begin_selection(2, 0);
    pane.update_selection(2, 5);
    assert_eq!(pane.selection_text(), None);
}

#[test]
fn selection_contains_is_inclusive_of_bounds() {
    let selection = Selection {
        anchor: (0, 2),
        focus: (2, 1),
    };
    assert_eq!(selection.normalized(), ((0, 2), (2, 1)));
    assert!(!selection.contains(0, 1));
    assert!(selection.contains(0, 2));
    assert!(selection.contains(0, 3));
    assert!(selection.contains(1, 0));
    assert!(selection.contains(1, 19));
    assert!(selection.contains(2, 1));
    assert!(!selection.contains(2, 2));
    assert!(!selection.contains(3, 0));
    assert!(!selection.contains(0, 0));
}

#[test]
fn selection_clears_on_attach_replay_detach_and_resize() {
    let mut pane = text_pane(20, 5, b"hello\r\nworld");
    pane.begin_selection(0, 0);
    pane.update_selection(0, 4);
    assert_eq!(pane.selection_text().as_deref(), Some("hello"));

    pane.attach_replay(2, b"again", 20, 5);
    assert_eq!(pane.selection(), None);

    pane.begin_selection(0, 0);
    pane.update_selection(0, 3);
    pane.resize(24, 5);
    assert_eq!(pane.selection(), None);

    // A same-size resize clears the selection too, like it resets scrollback.
    pane.begin_selection(0, 0);
    pane.update_selection(0, 3);
    pane.resize(24, 5);
    assert_eq!(pane.selection(), None);

    pane.begin_selection(0, 0);
    pane.update_selection(0, 3);
    pane.detach();
    assert_eq!(pane.selection(), None);
}

#[test]
fn selection_while_scrolled_back_reads_displayed_history_rows() {
    let mut pane = filled_console(5, 20);
    let live_top = pane.screen_text().lines().next().map(str::to_owned);
    pane.scroll_up(2);
    let top = pane
        .screen_text()
        .lines()
        .next()
        .expect("scrolled top row")
        .to_owned();
    assert_ne!(Some(top.clone()), live_top, "view must have moved up");
    let last_col = u16::try_from(top.len()).expect("row length") - 1;
    pane.begin_selection(0, 0);
    pane.update_selection(0, last_col);
    assert_eq!(pane.selection_text(), Some(top));
}

#[test]
fn feed_clears_selection_when_screen_scrolls_or_rewrites_cells() {
    // Scrolling output invalidates a screen-cell selection made above the live bottom.
    let mut pane = text_pane(20, 5, b"alpha\r\nbeta");
    pane.begin_selection(0, 0);
    pane.update_selection(1, 1);
    pane.end_selection();
    assert_eq!(pane.selection_text().as_deref(), Some("alpha\nbe"));
    assert!(pane.feed(2, b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\n"));
    assert_eq!(
        pane.selection(),
        None,
        "scrolling feed must drop the stale selection"
    );
    assert_eq!(pane.selection_text(), None);
    assert!(pane.screen_text().contains("six"));
    assert!(!pane.screen_text().contains("alpha"));

    // Overwriting cells in place without scrolling also drops the selection so cannot copy
    // text that differs from the highlight.
    let mut pane = text_pane(20, 5, b"hello");
    pane.begin_selection(0, 0);
    pane.update_selection(0, 4);
    pane.end_selection();
    assert_eq!(pane.selection_text().as_deref(), Some("hello"));
    assert!(pane.feed(2, b"\rHELLO"));
    assert_eq!(pane.selection(), None);
    assert_eq!(pane.selection_text(), None);
    assert!(pane.screen_text().starts_with("HELLO"));
}

#[test]
fn feed_during_active_drag_keeps_selection_until_drag_ends() {
    // Output streaming while the pointer button is still held must not kill the drag.
    let mut pane = text_pane(20, 5, b"alpha\r\nbeta");
    pane.begin_selection(0, 0);
    pane.update_selection(0, 4);
    assert!(pane.feed(2, b"\r\ngamma"));
    assert_eq!(
        pane.selection(),
        Some(Selection {
            anchor: (0, 0),
            focus: (0, 4),
        }),
        "feed during an active drag must keep the selection"
    );
    pane.update_selection(1, 1);
    assert_eq!(
        pane.selection_text().as_deref(),
        Some("alpha\nbe"),
        "drag continuing after mid-drag output copies the dragged text"
    );

    // Once the drag ends the highlight stays until the next output chunk clears it.
    pane.end_selection();
    assert_eq!(pane.selection_text().as_deref(), Some("alpha\nbe"));
    assert!(pane.feed(3, b"\r\nmore"));
    assert_eq!(pane.selection(), None);
    assert_eq!(pane.selection_text(), None);
}
