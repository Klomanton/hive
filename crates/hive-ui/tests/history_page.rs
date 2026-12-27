//! History page rendering and app resume flow tests (T11, spec §3 UC-7).

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionId, SessionState, SessionSummary};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use hive_ui::history::HistoryView;
use hive_ui::i18n;
use hive_ui::views::history as history_view;
use iced::advanced::widget::Tree;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn session(id: &str, project: &str, state: SessionState, title: &str) -> SessionSummary {
    SessionSummary {
        id: SessionId::new(id),
        project_path: PathBuf::from(project),
        title: Some(title.to_owned()),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state,
        pi_session_id: Some(id.to_owned()),
        pi_session_file: Some(PathBuf::from(format!("/tmp/pi-sessions/{id}.jsonl"))),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: None,
    }
}

fn start_daemon(env: &SandboxEnv) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(console_binary_path().expect("fake-console binary")),
        pi_extra_args: Vec::new(),
    };
    let handle = std::thread::spawn(move || hive_daemon::run(options));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        socket_path.exists(),
        "hived did not create {}",
        socket_path.display()
    );
    (socket_path, handle)
}

fn pump_until(app: &mut App, timeout: Duration, mut done: impl FnMut(&App) -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = app.update(Message::Tick);
        if done(app) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn shutdown(socket_path: &Path, handle: JoinHandle<Result<(), DaemonError>>) {
    let mut client = DaemonClient::connect(socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

/// T11: the history page renders entries and its empty state headlessly.
#[test]
fn history_page_renders_entries_and_empty_state() {
    let sessions = vec![
        session("s-1", "/work/hive", SessionState::Done, "Fix PVZ"),
        session(
            "s-2",
            "/work/salistica",
            SessionState::Running,
            "Add history",
        ),
    ];
    let view = HistoryView::new(sessions);
    let element = history_view::view(&view, Some(i18n::daemon_unavailable()));
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let mut filtered = HistoryView::new(vec![session(
        "s-1",
        "/work/hive",
        SessionState::Done,
        "Fix PVZ",
    )]);
    filtered.search("no-such-session");
    assert!(filtered.entries().is_empty());
    let empty = history_view::view(&filtered, None);
    let tree = Tree::new(&empty);
    assert!(count_nodes(&tree) > 0);
}

/// T11 / UC-7: close a session in the app, find it in history and resume it with a live console.
#[test]
fn app_history_resumes_closed_session_with_console() {
    let env = SandboxEnv::new();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();
    let (socket_path, handle) = start_daemon(&env);

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let _ = app.update(Message::BeginAddProject);
    let _ = app.update(Message::FolderPickerNavigate(project_path.clone()));
    let _ = app.update(Message::FolderPickerConfirm);
    assert!(
        app.status().is_none(),
        "projects.add failed: {:?}",
        app.status()
    );

    let _ = app.update(Message::NewSession);
    let created = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id != "session-1" && tab.id.contains('-'))
    });
    assert!(
        created,
        "daemon session tab did not appear: {:?}",
        app.session_tabs().tabs()
    );
    let session_id = app
        .session_tabs()
        .tabs()
        .last()
        .expect("created session tab")
        .id
        .clone();
    let attached = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        attached,
        "console did not attach with the banner; status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );

    let _ = app.update(Message::RequestCloseTab(session_id.clone()));
    let _ = app.update(Message::ConfirmCloseTab);
    assert!(
        !app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "closing the tab must remove it"
    );
    assert!(
        app.status().is_none(),
        "sessions.close failed: {:?}",
        app.status()
    );
    // Drain the daemon's `sessions.removed` notification before resuming the same session id.
    let drain = Instant::now() + Duration::from_millis(150);
    while Instant::now() < drain {
        let _ = app.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }

    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    assert!(
        app.status().is_none(),
        "sessions.list failed: {:?}",
        app.status()
    );
    assert!(
        app.history()
            .entries()
            .iter()
            .any(|entry| entry.id.as_str() == session_id),
        "history must contain the closed session: {:?}",
        app.history().entries()
    );

    let _ = app.update(Message::OpenHistoryEntry(session_id.clone()));
    assert_eq!(app.page(), AppPage::Workspace);
    assert!(app.status().is_none(), "resume failed: {:?}", app.status());
    assert!(
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "resumed session tab missing: {:?}",
        app.session_tabs().tabs()
    );
    let resumed = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_console(&session_id).is_some_and(|console| {
            console.attached && console.screen_text().contains(CONSOLE_BANNER)
        })
    });
    assert!(
        resumed,
        "resumed console did not attach; status={:?}, console={:?}",
        app.status(),
        app.session_console(&session_id)
    );
    drop(app);
    shutdown(&socket_path, handle);
}

/// T11 / spec §12: opening history without a daemon is safe and shows readable text.
#[test]
fn opening_history_without_daemon_shows_status_line() {
    let env = SandboxEnv::new();
    std::fs::write(
        env.config_dir().join("config.toml"),
        "[general]\nproject_roots = []\n",
    )
    .expect("write sandbox config");

    let mut app = App::new();
    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);

    let status = app.status().expect("daemon-unavailable status line");
    assert!(
        status.contains(i18n::daemon_unavailable()),
        "unexpected status line: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(app.history().entries().is_empty());
    assert!(!app.history().empty_text().is_empty());

    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}
