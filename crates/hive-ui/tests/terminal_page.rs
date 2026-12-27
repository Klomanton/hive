//! Terminal page headless rendering and shell input (T21; spec §3 UC-9, §12).

use std::fs;
use std::path::Path;
use std::time::Duration;

use hive_core::config::General;
use hive_core::Config;
use hive_ui::app::{App, AppPage, Message};
use hive_ui::i18n;
use hive_ui::terminal::TerminalTabs;
use hive_ui::views::terminal as terminal_view;
use iced::advanced::widget::Tree;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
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

fn git_repo(root: &Path, name: &str) -> std::path::PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
}

/// Spec §12: every terminal-page UI string is English in v1 (Russian arrives only in v1.7).
#[test]
fn terminal_page_strings_are_english() {
    let strings = [
        i18n::terminal_button(),
        i18n::terminal_title(),
        i18n::terminal_back(),
        i18n::terminal_open(),
        i18n::terminal_close(),
        i18n::terminal_input_placeholder(),
        i18n::terminal_send(),
        i18n::terminal_empty(),
        i18n::terminal_no_active_project(),
        i18n::terminal_pane_unavailable(),
        i18n::terminal_input_failed(),
    ];
    for value in strings {
        assert!(
            !value.trim().is_empty(),
            "terminal UI string must not be empty"
        );
        assert!(
            !value
                .chars()
                .any(|ch| ('\u{0400}'..='\u{04FF}').contains(&ch)),
            "v1 UI string must be English: {value:?}"
        );
    }
}

/// T21: the terminal page renders its empty state with zero tabs and with no project.
#[test]
fn terminal_page_empty_state_renders_headlessly() {
    let tabs = TerminalTabs::new();
    let element = terminal_view::view(&tabs, "");
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    let _ = app.update(Message::OpenTerminal);
    assert_eq!(app.page(), AppPage::Terminal);
    assert_eq!(app.terminal_tabs().tab_count(), 0);
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    let _ = app.update(Message::TerminalOpenTab);
    assert_eq!(app.terminal_tabs().tab_count(), 0);
    assert_eq!(app.status(), Some(i18n::terminal_no_active_project()));

    let _ = app.update(Message::CloseTerminal);
    assert_eq!(app.page(), AppPage::Workspace);
}

/// T21 / UC-9: a live pane renders its screen text and accepts a command line.
#[test]
fn terminal_page_live_pane_renders_and_receives_input() {
    let project = tempfile::tempdir().expect("tempdir");
    let mut tabs = TerminalTabs::new();
    let id = tabs.open(project.path(), "shell");
    assert_eq!(tabs.tab_count(), 1);
    assert_eq!(tabs.active(), Some(id));
    assert!(tabs.tabs()[0].pane.is_some(), "shell pane must spawn");

    tabs.active_pane_mut()
        .expect("active pane")
        .send_line("echo T21_READY")
        .expect("send line");
    let output = tabs
        .active_pane_mut()
        .expect("active pane")
        .wait_for_output("T21_READY", Duration::from_secs(5))
        .expect("shell echoed marker");
    assert!(output.contains("T21_READY"));
    assert!(tabs
        .active_screen_text()
        .is_some_and(|screen| screen.contains("T21_READY")));

    {
        let element =
            terminal_view::view_with_status(&tabs, "echo next", Some("ready"), None, false);
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    assert!(tabs.close(id));
    assert_eq!(tabs.tab_count(), 0);
    let element = terminal_view::view(&tabs, "");
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

/// T21: opening and closing terminal tabs from the app stays independent from session tabs.
#[test]
fn app_terminal_tab_open_submit_and_close() {
    let root = tempfile::tempdir().expect("tempdir");
    let _repo = git_repo(root.path(), "repo");
    let mut app = App::local(config_with_root(root.path()));

    let _ = app.update(Message::OpenTerminal);
    assert_eq!(app.page(), AppPage::Terminal);
    let _ = app.update(Message::TerminalOpenTab);
    assert_eq!(app.terminal_tabs().tab_count(), 1);
    assert!(app.terminal_tabs().active_pane().is_some());
    assert!(app.session_tabs().tabs().is_empty());

    let _ = app.update(Message::TerminalInputChanged("echo APP_T21".to_owned()));
    assert_eq!(app.terminal_input(), "echo APP_T21");
    let _ = app.update(Message::TerminalSubmit);
    assert!(app.terminal_input().is_empty());
    assert!(app.status().is_none(), "submit failed: {:?}", app.status());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    let id = app.terminal_tabs().active().expect("active terminal tab");
    let _ = app.update(Message::TerminalCloseTab(id));
    assert_eq!(app.terminal_tabs().tab_count(), 0);
    assert!(app.terminal_tabs().tabs().is_empty());
    assert!(app.session_tabs().tabs().is_empty());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }
}
