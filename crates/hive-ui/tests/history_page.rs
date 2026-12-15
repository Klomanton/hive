//! History page rendering and app resume flow tests (T11, spec §3 UC-7).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionId, SessionState, SessionSummary};
use hive_daemon::DaemonError;
use hive_testkit::{binary_path, scenario_path, write_session_file, SandboxEnv, Scenario};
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

fn start_daemon(
    env: &SandboxEnv,
    scenario: &str,
) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path(scenario).to_string_lossy().into_owned(),
        ],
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

struct EnvVarGuard {
    key: &'static str,
    previous: Option<OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, value: &Path) -> Self {
        let previous = std::env::var_os(key);
        std::env::set_var(key, value);
        Self { key, previous }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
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
    let element = history_view::view(&view, Some(i18n::DAEMON_UNAVAILABLE));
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

/// T11 / UC-7: close a session in the app, find it in history and resume it with its messages.
#[test]
fn app_history_resumes_closed_session_with_restored_messages() {
    let env = SandboxEnv::new();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let scenario = Scenario::load(scenario_path("session_history")).expect("load scenario");
    let session_file = env.root().join("pi-session.jsonl");
    write_session_file(
        &session_file,
        "pi-session-1",
        &project_path.to_string_lossy(),
        &scenario.messages,
    )
    .expect("write session file");
    let _session_file_env = EnvVarGuard::set("FAKE_PI_SESSION_FILE", &session_file);

    let (socket_path, handle) = start_daemon(&env, "session_history");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let _ = app.update(Message::ProjectInputChanged(
        project_path.to_string_lossy().into_owned(),
    ));
    let _ = app.update(Message::SubmitProject);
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

    let _ = app.update(Message::ComposerChanged("Say hello".to_owned()));
    let _ = app.update(Message::SendPrompt);
    assert!(
        app.status().is_none(),
        "sessions.prompt failed: {:?}",
        app.status()
    );
    let settled = pump_until(&mut app, Duration::from_secs(10), |app| {
        let has_reply = app.session_chat(&session_id).is_some_and(|chat| {
            chat.messages()
                .iter()
                .any(|message| message.role == "assistant" && message.text == "Reply")
        });
        let tab_settled = app
            .session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state.is_terminal());
        has_reply && tab_settled
    });
    assert!(
        settled,
        "prompt reply did not arrive; status={:?}, tabs={:?}",
        app.status(),
        app.session_tabs().tabs()
    );

    let _ = app.update(Message::RequestCloseTab(session_id.clone()));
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
    let messages = app
        .session_chat(&session_id)
        .expect("resumed chat")
        .messages()
        .to_vec();
    assert!(
        messages
            .iter()
            .any(|message| message.role == "user" && message.text == "Hello"),
        "restored messages missing user Hello: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.role == "assistant" && message.text == "Hi there"),
        "restored messages missing assistant Hi there: {messages:?}"
    );
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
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
        status.contains(i18n::DAEMON_UNAVAILABLE),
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

#[test]
fn opening_history_entry_with_deleted_session_file_opens_empty_chat_with_marker() {
    let env = SandboxEnv::new();
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let scenario = Scenario::load(scenario_path("session_history")).expect("load scenario");
    let session_file = env.root().join("pi-session.jsonl");
    write_session_file(
        &session_file,
        "pi-session-1",
        &project_path.to_string_lossy(),
        &scenario.messages,
    )
    .expect("write session file");
    let _session_file_env = EnvVarGuard::set("FAKE_PI_SESSION_FILE", &session_file);

    let (socket_path, handle) = start_daemon(&env, "session_history");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    let _ = app.update(Message::ProjectInputChanged(
        project_path.to_string_lossy().into_owned(),
    ));
    let _ = app.update(Message::SubmitProject);
    let _ = app.update(Message::NewSession);
    let created = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id != "session-1" && tab.id.contains('-'))
    });
    assert!(created, "daemon session tab did not appear");
    let session_id = app
        .session_tabs()
        .tabs()
        .last()
        .expect("created session tab")
        .id
        .clone();

    let _ = app.update(Message::ComposerChanged("Say hello".to_owned()));
    let _ = app.update(Message::SendPrompt);
    let replied = pump_until(&mut app, Duration::from_secs(10), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state.is_terminal())
    });
    assert!(replied, "session did not settle before closing");

    let _ = app.update(Message::RequestCloseTab(session_id.clone()));
    assert!(
        !app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "closing the tab must remove it"
    );

    std::fs::remove_file(&session_file).expect("delete pi session file");

    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    let _ = app.update(Message::OpenHistoryEntry(session_id.clone()));

    assert_eq!(app.page(), AppPage::Workspace);
    assert!(
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "resumed session tab must open even when history is unavailable: {:?}",
        app.session_tabs().tabs()
    );
    let chat = app
        .session_chat(&session_id)
        .expect("chat for resumed session");
    assert!(
        chat.messages().is_empty(),
        "chat must start empty: {:?}",
        chat.messages()
    );
    let status = app.status().expect("history unavailable marker");
    assert!(
        status.contains(i18n::HISTORY_UNAVAILABLE),
        "unexpected marker: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "marker must be one line: {status:?}"
    );
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}
