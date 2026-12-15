use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_daemon::DaemonError;
use hive_testkit::{binary_path, scenario_path, SandboxEnv};
use hive_ui::app::{App, Message};
use hive_ui::client::DaemonClient;
use hive_ui::i18n;
use hive_ui::sessions::StatusBadge;

fn start_daemon(
    scenario: &str,
) -> (
    SandboxEnv,
    std::path::PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let env = SandboxEnv::new();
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
    (env, socket_path, handle)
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

#[test]
fn app_creates_session_prompts_and_receives_daemon_events() {
    let (env, socket_path, handle) = start_daemon("basic_run");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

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
    assert_eq!(app.selected_project(), Some(project_path.as_path()));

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
    assert_ne!(session_id, "session-1");
    assert!(
        app.status().is_none(),
        "sessions.create failed: {:?}",
        app.status()
    );

    let _ = app.update(Message::ComposerChanged("Say hello".to_owned()));
    let _ = app.update(Message::SendPrompt);
    assert!(
        app.status().is_none(),
        "sessions.prompt failed: {:?}",
        app.status()
    );

    let settled = pump_until(&mut app, Duration::from_secs(10), |app| {
        let has_message = app.session_chat(&session_id).is_some_and(|chat| {
            chat.messages()
                .iter()
                .any(|message| message.role == "assistant" && message.text == "Hello, world")
        });
        let tab_settled = app
            .session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state.is_terminal());
        has_message && tab_settled
    });
    assert!(
        settled,
        "assistant message or settled state did not arrive; status={:?}, tabs={:?}, chat={:?}",
        app.status(),
        app.session_tabs().tabs(),
        app.session_chat(&session_id)
            .map(|chat| chat.messages().to_vec())
    );
    let tab = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == session_id)
        .expect("session tab still open");
    assert_eq!(tab.state, SessionState::Done);
    assert_eq!(tab.badge, StatusBadge::Done);
    assert_ne!(tab.state, SessionState::Error);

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
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

#[test]
fn app_without_daemon_opens_locally_with_status_line() {
    let env = SandboxEnv::new();
    std::fs::write(
        env.config_dir().join("config.toml"),
        "[general]\nproject_roots = []\n",
    )
    .expect("write sandbox config");

    let mut app = App::new();
    let status = app.status().expect("daemon-unavailable status line");
    assert!(
        status.contains(i18n::DAEMON_UNAVAILABLE),
        "unexpected status line: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(
        !status.to_ascii_lowercase().contains("panic"),
        "status must not contain a stack trace: {status:?}"
    );

    let _ = app.update(Message::NewSession);
    assert_eq!(app.session_tabs().tabs().len(), 1);
    assert_eq!(app.session_tabs().tabs()[0].id, "session-1");
}

#[test]
fn app_can_stop_during_daemon_run_and_not_after_settle() {
    let (env, socket_path, handle) = start_daemon("slow_stream");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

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
    assert!(
        app.status().is_none(),
        "sessions.prompt failed: {:?}",
        app.status()
    );

    let running = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_chat(&session_id)
            .is_some_and(|chat| chat.can_stop())
    });
    assert!(
        running,
        "can_stop must become true while the daemon run is active; status={:?}, chat={:?}",
        app.status(),
        app.session_chat(&session_id)
            .map(|chat| (chat.can_stop(), chat.streaming_text().to_owned()))
    );

    let settled = pump_until(&mut app, Duration::from_secs(10), |app| {
        let tab_settled = app
            .session_tabs()
            .tabs()
            .iter()
            .find(|tab| tab.id == session_id)
            .is_some_and(|tab| tab.state.is_terminal());
        let chat_settled = app
            .session_chat(&session_id)
            .is_some_and(|chat| !chat.can_stop() && chat.streaming_text().is_empty());
        tab_settled && chat_settled
    });
    assert!(
        settled,
        "can_stop must become false after settle; status={:?}, tabs={:?}",
        app.status(),
        app.session_tabs().tabs()
    );

    drop(app);
    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

/// B: opening a daemon session from sessions.list populates its chat via sessions.messages.
#[test]
fn app_loads_daemon_session_messages_from_sessions_list() {
    let (env, socket_path, handle) = start_daemon("session_history");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config.pi.binary = "/nonexistent/pi".to_owned();

    let mut first = App::with_socket(socket_path.clone(), config.clone());
    assert!(
        first.status().is_none(),
        "unexpected status after connecting: {:?}",
        first.status()
    );
    let _ = first.update(Message::ProjectInputChanged(
        project_path.to_string_lossy().into_owned(),
    ));
    let _ = first.update(Message::SubmitProject);
    let _ = first.update(Message::NewSession);
    let created = pump_until(&mut first, Duration::from_secs(3), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id != "session-1" && tab.id.contains('-'))
    });
    assert!(created, "daemon session tab did not appear");
    let session_id = first
        .session_tabs()
        .tabs()
        .last()
        .expect("created session tab")
        .id
        .clone();
    drop(first);

    let second = App::with_socket(socket_path.clone(), config);
    assert!(
        second.status().is_none(),
        "unexpected status after reconnect: {:?}",
        second.status()
    );
    assert!(
        second
            .session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == session_id),
        "existing daemon session tab missing after reconnect: {:?}",
        second.session_tabs().tabs()
    );
    let messages = second
        .session_chat(&session_id)
        .expect("chat for loaded daemon session")
        .messages()
        .to_vec();
    assert!(
        messages
            .iter()
            .any(|message| message.role == "user" && message.text == "Hello"),
        "sessions.messages history missing user Hello: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.role == "assistant" && message.text == "Hi there"),
        "sessions.messages history missing assistant Hi there: {messages:?}"
    );
    drop(second);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

/// C: submitting with a daemon connected but no active session shows status and keeps input.
#[test]
fn submit_without_active_session_shows_status_and_keeps_input() {
    let (env, socket_path, handle) = start_daemon("basic_run");
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(app.session_tabs().tabs().is_empty());
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::ComposerChanged("Hello".to_owned()));
    let _ = app.update(Message::SendPrompt);
    let status = app
        .status()
        .expect("status line for missing active session");
    assert!(
        status.contains(i18n::NO_ACTIVE_SESSION),
        "unexpected status: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert_eq!(app.active_input(), Some("Hello"), "input must be kept");
    assert!(
        app.active_chat()
            .is_some_and(|chat| chat.messages().is_empty()),
        "must not append a local placeholder message"
    );
    assert!(app.session_tabs().tabs().is_empty());
    drop(app);

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    drop(env);
}

/// E: failing request retains ClientError details and renders the status toggle headlessly.
#[test]
fn failing_request_keeps_error_details_and_renders_headlessly() {
    use iced::advanced::widget::Tree;

    let (env, socket_path, handle) = start_daemon("basic_run");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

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

    let mut client = DaemonClient::connect(&socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");

    let _ = app.update(Message::ComposerChanged("Hello".to_owned()));
    let _ = app.update(Message::SendPrompt);
    let status = app.status().expect("failure status line");
    assert!(
        status.contains(i18n::REQUEST_FAILED),
        "unexpected status: {status:?}"
    );
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    let details = app.error_details().expect("error details retained");
    assert!(!details.trim().is_empty(), "details must not be empty");
    assert!(
        !details.contains('\n'),
        "details must be one line: {details:?}"
    );
    assert!(!app.details_open());

    let _ = app.update(Message::ToggleDetails);
    assert!(app.details_open());
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(1 + tree.children.len() > 0);
    }
    let _ = app.update(Message::ToggleDetails);
    assert!(!app.details_open());

    drop(app);
    drop(env);
}
