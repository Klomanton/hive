//! App-level tests for the interactive "Add project" folder picker overlay.

use std::fs;
use std::path::Path;

use hive_core::config::General;
use hive_core::Config;
use hive_ui::app::{App, Message};
use hive_ui::folder_picker::FolderPicker;
use hive_ui::views;
use iced::advanced::widget::Tree;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

fn config_with_root(root: &Path) -> Config {
    Config {
        general: General {
            project_roots: vec![root.display().to_string()],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn key_event(key: Key, named: Named, code: Code, ctrl: bool) -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(named),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: if ctrl {
            Modifiers::CTRL
        } else {
            Modifiers::empty()
        },
        text: None,
        repeat: false,
    })
}

#[test]
fn add_project_flow_browses_and_confirms_folder() {
    let root = tempfile::tempdir().expect("tempdir");
    let root_canonical = fs::canonicalize(root.path()).expect("canonical root");
    fs::create_dir(root.path().join("beta")).expect("beta");
    let alpha = root.path().join("alpha");
    fs::create_dir_all(alpha.join("nested")).expect("alpha/nested");
    let nested_canonical = fs::canonicalize(alpha.join("nested")).expect("canonical nested");

    let mut app = App::local(config_with_root(root.path()));
    assert!(app.selected_project().is_none());
    assert!(!app.folder_picker_open());

    let _ = app.update(Message::BeginAddProject);
    assert!(app.folder_picker_open());
    let picker = app.folder_picker().expect("picker open");
    assert_eq!(picker.current_dir(), root_canonical.as_path());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    // Sidebar no longer exposes a manual path form: opening the picker only opens the overlay.
    assert!(app.projects().entries().is_empty());

    // Path field + Enter navigates to the nested directory.
    let _ = app.update(Message::FolderPickerPathChanged(
        nested_canonical.display().to_string(),
    ));
    let _ = app.update(Message::FolderPickerPathSubmitted);
    let picker = app.folder_picker().expect("picker open");
    assert!(picker.error().is_none());
    assert_eq!(picker.current_dir(), nested_canonical.as_path());

    // Up goes back to alpha, then clicking a subfolder enters nested again.
    let _ = app.update(Message::FolderPickerUp);
    let alpha_canonical = fs::canonicalize(&alpha).expect("canonical alpha");
    assert_eq!(
        app.folder_picker().expect("picker").current_dir(),
        alpha_canonical.as_path()
    );
    assert_eq!(
        app.folder_picker()
            .expect("picker")
            .entries()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["nested"]
    );
    let _ = app.update(Message::FolderPickerNavigate(alpha.join("nested")));
    assert_eq!(
        app.folder_picker().expect("picker").current_dir(),
        nested_canonical.as_path()
    );

    let _ = app.update(Message::FolderPickerConfirm);
    assert!(!app.folder_picker_open());
    assert_eq!(app.selected_project(), Some(nested_canonical.as_path()));
    assert!(app
        .projects()
        .entries()
        .iter()
        .any(|entry| entry.path == nested_canonical && entry.valid));
}

#[test]
fn error_path_keeps_picker_open_and_confirm_adds_current_dir() {
    let root = tempfile::tempdir().expect("tempdir");
    let root_canonical = fs::canonicalize(root.path()).expect("canonical root");
    fs::create_dir(root.path().join("child")).expect("child");
    let missing = root.path().join("does-not-exist");

    let mut app = App::local(config_with_root(root.path()));
    let _ = app.update(Message::BeginAddProject);

    let _ = app.update(Message::FolderPickerNavigate(missing));
    assert!(app.folder_picker_open());
    let picker = app.folder_picker().expect("picker");
    assert!(picker.error().is_some());
    assert_eq!(picker.current_dir(), root_canonical.as_path());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    let _ = app.update(Message::FolderPickerConfirm);
    assert!(!app.folder_picker_open());
    assert_eq!(app.selected_project(), Some(root_canonical.as_path()));
}

#[test]
fn cancel_closes_picker_without_adding_project() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::create_dir(root.path().join("child")).expect("child");
    let mut app = App::local(config_with_root(root.path()));

    let _ = app.update(Message::BeginAddProject);
    assert!(app.folder_picker_open());
    let _ = app.update(Message::CancelAddProject);
    assert!(!app.folder_picker_open());
    assert!(app.selected_project().is_none());
    assert!(app.projects().entries().is_empty());
}

#[test]
fn escape_closes_folder_picker() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut app = App::local(config_with_root(root.path()));

    let _ = app.update(Message::BeginAddProject);
    assert!(app.folder_picker_open());
    let escape = key_event(
        Key::Named(Named::Escape),
        Named::Escape,
        Code::Escape,
        false,
    );
    let _ = app.update(escape);
    assert!(!app.folder_picker_open());
    assert!(app.projects().entries().is_empty());
}

#[test]
fn folder_picker_view_renders_headlessly_with_and_without_error() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::create_dir(root.path().join("child")).expect("child");

    let picker = FolderPicker::open(root.path());
    let element = views::folder_picker::view(&picker);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let empty_dir = tempfile::tempdir().expect("empty tempdir");
    let empty_picker = FolderPicker::open(empty_dir.path());
    assert!(empty_picker.entries().is_empty());
    let empty_element = views::folder_picker::view(&empty_picker);
    let empty_tree = Tree::new(&empty_element);
    assert!(count_nodes(&empty_tree) > 0);

    let mut errored = FolderPicker::open(root.path());
    errored.navigate(&root.path().join("missing"));
    assert!(errored.error().is_some());
    let error_element = views::folder_picker::view(&errored);
    let error_tree = Tree::new(&error_element);
    assert!(count_nodes(&error_tree) > 0);
}
