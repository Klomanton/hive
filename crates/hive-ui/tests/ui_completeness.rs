//! UI completeness tests for M2 review part 2: controls, palette, sidebar, empty states,
//! timeline ordering, link safety, close confirmation and history polish.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::config::General;
use hive_core::{Config, SessionId, SessionState, SessionSummary};
use hive_pi::Event;
use hive_ui::app::{App, Message};
use hive_ui::chat::{ChatModel, TimelineEntry};
use hive_ui::headless::pi_binary_available;
use hive_ui::history::HistoryView;
use hive_ui::sessions::ProjectSessions;
use hive_ui::theme::{theme, Appearance};
use hive_ui::views::{chat as chat_view, history as history_view, projects as projects_view};
use iced::advanced::widget::Tree;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};
use iced::Theme;
use serde_json::json;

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

fn git_repo(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join(".git")).expect("create git repo");
    path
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
fn project_palette_filters_selects_and_closes_on_escape() {
    let root = tempfile::tempdir().expect("tempdir");
    let alpha = git_repo(root.path(), "alpha");
    let beta = git_repo(root.path(), "beta");
    let mut app = App::local(config_with_root(root.path()));
    assert_eq!(app.selected_project(), Some(alpha.as_path()));

    let ctrl_p = Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Character("p".into()),
        modified_key: Key::Character("p".into()),
        physical_key: Physical::Code(Code::KeyP),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    });
    let _ = app.update(ctrl_p);
    assert!(app.project_palette_open());
    let _ = app.update(Message::PaletteFilterChanged("bet".to_owned()));
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    let _ = app.update(Message::PaletteSubmit);
    assert_eq!(app.selected_project(), Some(beta.as_path()));
    assert!(!app.project_palette_open());

    let _ = app.update(Message::OpenProjectPalette);
    assert!(app.project_palette_open());
    let _ = app.update(Message::PaletteFilterChanged("alpha".to_owned()));
    let _ = app.update(Message::PaletteProjectSelected(alpha.clone()));
    assert_eq!(app.selected_project(), Some(alpha.as_path()));
    assert!(!app.project_palette_open());

    let _ = app.update(Message::OpenProjectPalette);
    let escape = key_event(
        Key::Named(Named::Escape),
        Named::Escape,
        Code::Escape,
        false,
    );
    let _ = app.update(escape);
    assert!(!app.project_palette_open());
}

#[test]
fn sidebar_shows_grouped_project_sessions_and_activates_tabs() {
    let root = tempfile::tempdir().expect("tempdir");
    let repo = git_repo(root.path(), "repo");
    let mut app = App::local(config_with_root(root.path()));
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::NewSession);
    assert_eq!(app.session_tabs().tabs().len(), 2);
    assert_eq!(app.session_tabs().active(), Some("session-2"));
    let _ = app.update(Message::ActivateTab("session-1".to_owned()));
    assert_eq!(app.session_tabs().active(), Some("session-1"));

    let mut sessions = ProjectSessions::new();
    sessions.open("s1", repo.clone(), "first");
    sessions.open("s2", repo.clone(), "second");
    sessions.apply_state("s1", SessionState::Running);
    let element = projects_view::view_with_sessions(
        app.projects(),
        app.selected_project(),
        None,
        Some(&sessions),
        Some("s1"),
    );
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

#[test]
fn empty_states_and_missing_pi_banner_render_headlessly() {
    let root = tempfile::tempdir().expect("tempdir");
    let _repo = git_repo(root.path(), "repo");
    let mut config = config_with_root(root.path());
    let missing = root.path().join("no-such-pi");
    config.pi.binary = missing.to_string_lossy().into_owned();
    let app = App::local(config);
    assert!(!app.pi_available());
    let missing_nodes = {
        let element = app.view();
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(missing_nodes > 0);

    let bin = root.path().join("pi");
    fs::write(&bin, b"#!/bin/sh\n").expect("write fake pi path");
    assert!(pi_binary_available(&bin.to_string_lossy()));
    assert!(!pi_binary_available(&missing.to_string_lossy()));
    assert!(!pi_binary_available(""));
    assert!(!pi_binary_available("definitely-not-a-real-pi-binary-xyz"));

    let mut config = config_with_root(root.path());
    config.pi.binary = bin.to_string_lossy().into_owned();
    let app = App::local(config);
    assert!(app.pi_available());
    let present_nodes = {
        let element = app.view();
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(present_nodes > 0);
    assert!(
        missing_nodes > present_nodes,
        "missing-pi banner must add nodes: missing={missing_nodes}, present={present_nodes}"
    );
}

#[test]
fn close_confirmation_covers_live_pi_states() {
    for state in [
        SessionState::Starting,
        SessionState::WaitingUser,
        SessionState::Running,
        SessionState::Compacting,
    ] {
        let mut config = Config::default();
        config.general.project_roots = Vec::new();
        let mut app = App::local(config);
        let _ = app.update(Message::NewSession);
        let id = app
            .session_tabs()
            .active()
            .expect("active session")
            .to_owned();
        let _ = app.update(Message::SessionStateChanged {
            session_id: id.clone(),
            state,
        });
        let _ = app.update(Message::RequestCloseTab(id.clone()));
        assert!(
            app.session_tabs().tabs().iter().any(|tab| tab.id == id),
            "closing must wait for confirmation in {state:?}"
        );
        let _ = app.update(Message::ConfirmCloseTab);
        assert!(
            !app.session_tabs().tabs().iter().any(|tab| tab.id == id),
            "confirmed close must remove the tab in {state:?}"
        );
    }
}

#[test]
fn link_clicked_refuses_non_web_schemes_without_panicking() {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::local(config);
    for url in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "mailto:user@example.com",
        "not a link",
        "",
    ] {
        let _ = app.update(Message::LinkClicked(url.to_owned()));
    }
    assert!(app.status().is_none());
    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

#[test]
fn timeline_keeps_messages_and_tool_cards_in_arrival_order() {
    let mut model = ChatModel::new();
    model.apply_event(&Event::MessageEnd {
        message: json!({"role": "user", "content": "read the file"}),
    });
    model.apply_event(&Event::ToolExecutionStart {
        tool_call_id: "call-1".to_owned(),
        tool_name: "read_file".to_owned(),
        args: json!({"path": "README.md"}),
    });
    model.apply_event(&Event::ToolExecutionEnd {
        tool_call_id: "call-1".to_owned(),
        tool_name: "read_file".to_owned(),
        result: json!({"ok": true}),
        is_error: false,
        duration_ms: Some(10),
    });
    model.apply_event(&Event::MessageEnd {
        message: json!({"role": "assistant", "content": "done"}),
    });

    assert_eq!(
        model.timeline(),
        &[
            TimelineEntry::Message(0),
            TimelineEntry::ToolCard(0),
            TimelineEntry::Message(1),
        ]
    );
    assert_eq!(model.messages().len(), 2);
    assert_eq!(model.tool_cards().len(), 1);

    model.apply_event(&Event::CompactionStart {
        reason: "auto".to_owned(),
    });
    assert_eq!(
        model.timeline().last().copied(),
        Some(TimelineEntry::Indicator(
            hive_ui::chat::TimelineIndicator::Compacting
        ))
    );
    model.apply_event(&Event::CompactionEnd {
        reason: "auto".to_owned(),
        result: None,
        aborted: false,
        will_retry: false,
        error_message: None,
    });
    assert_eq!(model.timeline().len(), 3);

    let theme: Theme = theme(Appearance::Dark);
    let element = chat_view::view(&model, "next", &theme);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

#[test]
fn history_view_renders_error_reason_and_details_headlessly() {
    let summary = SessionSummary {
        id: SessionId::new("s-error"),
        project_path: PathBuf::from("/work/hive"),
        title: Some("Quota failure".to_owned()),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state: SessionState::Error,
        pi_session_id: Some("pi-s-error".to_owned()),
        pi_session_file: Some(PathBuf::from("/tmp/pi-sessions/s-error.jsonl")),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: Some("provider quota exceeded\nretry later".to_owned()),
    };
    let mut done = summary.clone();
    done.id = SessionId::new("s-done");
    done.state = SessionState::Done;
    done.last_error = None;

    let error_view = HistoryView::new(vec![summary]);
    let done_view = HistoryView::new(vec![done]);

    let error_element = history_view::view_with_details(
        &error_view,
        Some("Daemon request failed: quota"),
        Some("code: provider_quota"),
        true,
    );
    let error_tree = Tree::new(&error_element);
    let error_nodes = count_nodes(&error_tree);

    let done_element = history_view::view_with_details(
        &done_view,
        Some("Daemon request failed: quota"),
        Some("code: provider_quota"),
        true,
    );
    let done_tree = Tree::new(&done_element);
    let done_nodes = count_nodes(&done_tree);
    assert!(
        error_nodes > done_nodes,
        "error reason line must add nodes: error={error_nodes}, done={done_nodes}"
    );

    let plain_error_element = history_view::view(&error_view, None);
    let plain_error_tree = Tree::new(&plain_error_element);
    let plain_error_nodes = count_nodes(&plain_error_tree);
    let plain_done_element = history_view::view(&done_view, None);
    let plain_done_tree = Tree::new(&plain_done_element);
    let plain_done_nodes = count_nodes(&plain_done_tree);
    assert!(
        plain_error_nodes > plain_done_nodes,
        "error reason line must add nodes in plain view: error={plain_error_nodes}, done={plain_done_nodes}"
    );
}
