//! Wave U2b review fixes: single-overlay invariant and Esc closing overlays in reverse
//! `view()` stacking order.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::Config;
use hive_ui::app::{App, Message};
use hive_ui::select::SelectKind;
use iced::advanced::widget::Tree;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn render_nodes(element: iced::Element<'_, Message>) -> usize {
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn config_with_root(root: &Path) -> Config {
    Config {
        general: General {
            project_roots: vec![root.display().to_string()],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn git_repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
}

fn ctrl_char(ch: &str, code: Code) -> Message {
    let key = Key::Character(ch.into());
    Message::Keyboard(KeyEvent::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    })
}

fn escape() -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: Physical::Code(Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

fn app_with_repo() -> App {
    let root = tempfile::tempdir().expect("tempdir");
    git_repo(root.path(), "alpha");
    git_repo(root.path(), "beta");
    App::local(config_with_root(root.path()))
}

fn assert_only(app: &App, expected: &str) {
    let flags = [
        ("project_palette", app.project_palette_open()),
        ("command_palette", app.command_palette_open()),
        ("shortcuts", app.shortcuts_open()),
        ("settings", app.settings_open()),
        ("folder_picker", app.folder_picker_open()),
        ("select", app.select().is_some()),
        ("action_dialog", app.action_dialog().is_some()),
    ];
    for (name, open) in flags {
        assert_eq!(
            open,
            name == expected,
            "expected only {expected} open, but {name} is open={open} (expected={})",
            name == expected
        );
    }
}

#[test]
fn palettes_replace_each_other_in_both_orders() {
    let mut app = app_with_repo();
    let base_nodes = render_nodes(app.view());

    // Ctrl+P then Ctrl+K: command palette replaces the project palette.
    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert_only(&app, "project_palette");
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "command_palette");
    assert!(render_nodes(app.view()) > base_nodes);

    // Esc closes the command palette and must not reveal a stale project palette.
    let _ = app.update(escape());
    assert_only(&app, "");
    assert_eq!(render_nodes(app.view()), base_nodes);

    // Ctrl+K then Ctrl+P: project palette replaces the command palette.
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "command_palette");
    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert_only(&app, "project_palette");
    let _ = app.update(escape());
    assert_only(&app, "");
    assert_eq!(render_nodes(app.view()), base_nodes);
}

#[test]
fn open_settings_and_folder_picker_replace_any_open_overlay() {
    // Shortcuts -> settings -> Esc closes settings only, no stale shortcuts underneath.
    let mut app = app_with_repo();
    let _ = app.update(ctrl_char("/", Code::Slash));
    assert_only(&app, "shortcuts");
    let _ = app.update(Message::OpenSettings);
    assert_only(&app, "settings");
    let _ = app.update(escape());
    assert_only(&app, "");

    // Shortcuts -> folder picker.
    let _ = app.update(ctrl_char("/", Code::Slash));
    assert_only(&app, "shortcuts");
    let _ = app.update(Message::BeginAddProject);
    assert_only(&app, "folder_picker");
    let _ = app.update(escape());
    assert_only(&app, "");

    // Ctrl+K -> settings / folder picker / history select.
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "command_palette");
    let _ = app.update(Message::OpenSettings);
    assert_only(&app, "settings");
    let _ = app.update(escape());
    assert_only(&app, "");

    let _ = app.update(ctrl_char("k", Code::KeyK));
    let _ = app.update(Message::BeginAddProject);
    assert_only(&app, "folder_picker");
    let _ = app.update(escape());
    assert_only(&app, "");

    let _ = app.update(ctrl_char("k", Code::KeyK));
    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    assert_only(&app, "select");
    assert_eq!(
        app.select().map(|select| select.kind()),
        Some(SelectKind::HistoryProject)
    );
    let _ = app.update(escape());
    assert_only(&app, "");

    // Ctrl+P -> settings / folder picker / select.
    let _ = app.update(ctrl_char("p", Code::KeyP));
    let _ = app.update(Message::OpenSettings);
    assert_only(&app, "settings");
    let _ = app.update(escape());
    assert_only(&app, "");

    let _ = app.update(ctrl_char("p", Code::KeyP));
    let _ = app.update(Message::BeginAddProject);
    assert_only(&app, "folder_picker");
    let _ = app.update(escape());
    assert_only(&app, "");

    let _ = app.update(ctrl_char("p", Code::KeyP));
    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    assert_only(&app, "select");
    let _ = app.update(escape());
    assert_only(&app, "");
}

#[test]
fn settings_select_is_a_child_layer_closed_before_settings() {
    let mut app = App::local(Config::default());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsLanguage));
    assert!(app.settings_open());
    assert!(app.select().is_some());
    assert!(app.overlay_open());

    // Esc closes the select first; the settings modal stays open.
    let _ = app.update(escape());
    assert!(app.select().is_none());
    assert!(app.settings_open());
    let _ = app.update(escape());
    assert!(app.select().is_none());
    assert!(!app.settings_open());
    assert!(!app.overlay_open());

    // Opening another top-level overlay closes both the select and its settings parent.
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsLanguage));
    assert!(app.select().is_some());
    let _ = app.update(Message::OpenProjectPalette);
    assert_only(&app, "project_palette");
    let _ = app.update(escape());
    assert_only(&app, "");
}

#[test]
fn shortcuts_replace_existing_overlays_and_esc_closes_them() {
    let mut app = app_with_repo();
    let _ = app.update(Message::OpenSettings);
    assert_only(&app, "settings");
    let _ = app.update(ctrl_char("/", Code::Slash));
    assert_only(&app, "shortcuts");
    let _ = app.update(escape());
    assert_only(&app, "");

    let _ = app.update(ctrl_char("p", Code::KeyP));
    assert_only(&app, "project_palette");
    let _ = app.update(Message::ToggleShortcuts);
    assert_only(&app, "shortcuts");
    let _ = app.update(escape());
    assert_only(&app, "");
}

#[test]
fn project_and_command_palette_shortcuts_keep_blocking_other_overlays() {
    // Existing contract: Ctrl+K does not stack on settings, folder picker or another
    // select; it is ignored while those are open (no second overlay appears).
    let mut app = app_with_repo();
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "settings");
    let _ = app.update(Message::CloseSettings);

    let _ = app.update(Message::BeginAddProject);
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "folder_picker");
    let _ = app.update(Message::CancelAddProject);

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    let _ = app.update(ctrl_char("k", Code::KeyK));
    assert_only(&app, "select");
    let _ = app.update(Message::CloseSelect);
}
