//! Unit tests for the console pane view-model: replay/feed dedupe, resize, key encoding and
//! grid-size calculation.

use hive_core::SessionState;
use hive_ui::console::{
    encode_key, grid_size, ConsolePane, CELL_HEIGHT, CELL_WIDTH, MAX_COLS, MAX_ROWS, MIN_COLS,
    MIN_ROWS, SCROLLBACK_LINES,
};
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
