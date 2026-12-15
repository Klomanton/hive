//! RED skeletons for the terminal tab view model (T21; spec §3 UC-9, §12).

use hive_ui::terminal::TerminalTabs;

/// T21: opening, activating and closing tabs updates the active selection. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn open_close_and_activate_update_state() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut tabs = TerminalTabs::new();
    assert_eq!(tabs.tab_count(), 0);
    assert_eq!(tabs.active(), None);

    let first = tabs.open(project.path(), "shell 1");
    let second = tabs.open(project.path(), "shell 2");
    assert_ne!(first, second, "tabs in the same project need distinct ids");
    assert_eq!(tabs.tab_count(), 2);
    assert_eq!(tabs.active(), Some(second));

    tabs.activate(first);
    assert_eq!(tabs.active(), Some(first));

    assert!(tabs.close(second));
    assert!(!tabs.close(second));
    assert_eq!(tabs.tab_count(), 1);
    assert_eq!(tabs.active(), Some(first));
}

/// T21: closing one tab keeps the other tab alive. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn closing_one_tab_keeps_the_other() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut tabs = TerminalTabs::new();
    let first = tabs.open(project.path(), "shell 1");
    let second = tabs.open(project.path(), "shell 2");
    assert_eq!(tabs.active(), Some(second));

    assert!(tabs.close(second));
    assert_eq!(tabs.tab_count(), 1);
    assert_eq!(tabs.tabs()[0].id, first);
    assert_eq!(tabs.active(), Some(first));
}

/// T21 / UC-9: tabs remember their project directory and title. Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn tabs_remember_project_path_and_title() {
    let first_project = tempfile::tempdir().expect("tempdir");
    let second_project = tempfile::tempdir().expect("tempdir");
    let mut tabs = TerminalTabs::new();
    let first = tabs.open(first_project.path(), "first shell");
    let second = tabs.open(second_project.path(), "second shell");

    let open = tabs.tabs();
    assert_eq!(open.len(), 2);
    let first_tab = open
        .iter()
        .find(|tab| tab.id == first)
        .expect("first tab is listed");
    assert_eq!(first_tab.project_path, first_project.path());
    assert_eq!(first_tab.title, "first shell");
    let second_tab = open
        .iter()
        .find(|tab| tab.id == second)
        .expect("second tab is listed");
    assert_eq!(second_tab.project_path, second_project.path());
    assert_eq!(second_tab.title, "second shell");
}

/// T21 / spec §12: closing the last tab leaves a non-empty single-line empty-state text.
/// Red skeleton.
#[test]
#[ignore = "blocked by T21"]
fn closing_last_tab_leaves_empty_state_text() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut tabs = TerminalTabs::new();
    let empty_before = tabs.empty_text();
    assert!(!empty_before.trim().is_empty());
    assert!(!empty_before.contains('\n'));

    let id = tabs.open(project.path(), "shell");
    assert!(tabs.empty_text().is_empty());
    assert!(tabs.close(id));

    let empty_after = tabs.empty_text();
    assert!(!empty_after.trim().is_empty());
    assert!(!empty_after.contains('\n'));
}
