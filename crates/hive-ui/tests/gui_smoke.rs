use hive_ui::headless::{headless_smoke_nodes, shortcut_for, Action, EmptyState, KeyCombo};

fn combo(ctrl: bool, key: &str) -> KeyCombo {
    KeyCombo {
        ctrl,
        key: key.to_owned(),
    }
}

/// Spec §12: every required v1 shortcut maps to its action. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn required_shortcuts_map_to_actions() {
    let cases = [
        (combo(true, "n"), Action::NewSession),
        (combo(true, "p"), Action::ProjectPalette),
        (combo(true, "tab"), Action::NextTab),
        (combo(true, "w"), Action::CloseTab),
        (combo(false, "esc"), Action::CloseDialog),
        (combo(true, "enter"), Action::SendPrompt),
        (combo(true, "."), Action::Stop),
    ];

    for (key, expected) in cases {
        assert_eq!(shortcut_for(&key), Some(expected), "key = {key:?}");
    }
    assert_eq!(shortcut_for(&combo(false, "x")), None);
}

/// T8 acceptance: headless Iced renders the app tree without a window or GPU. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn headless_smoke_renders_nodes_without_window() {
    assert!(headless_smoke_nodes() > 0);
}

/// Spec §12: each empty state has a non-empty single-line English text. Red skeleton.
#[test]
#[ignore = "blocked by T8"]
fn empty_state_texts_are_non_empty_single_lines() {
    for state in [
        EmptyState::NoProjects,
        EmptyState::NoSessions,
        EmptyState::NoPi,
        EmptyState::NoModules,
    ] {
        let text = state.text();
        assert!(!text.trim().is_empty(), "empty text for {state:?}");
        assert!(
            !text.contains('\n'),
            "multi-line text for {state:?}: {text:?}"
        );
    }
}
