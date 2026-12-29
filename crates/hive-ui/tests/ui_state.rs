//! Persisted GUI tab state tests against a real sandbox daemon.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::app::{App, Message};
use hive_ui::client::DaemonClient;
use hive_ui::ui_state::{self, UiState, UI_STATE_FILE};
use serde_json::json;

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

fn shutdown_daemon(socket_path: &Path, handle: JoinHandle<Result<(), DaemonError>>) {
    let mut client = DaemonClient::connect(socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn create_session(client: &mut DaemonClient, project_path: &Path) -> String {
    let created = client
        .request(
            "sessions.create",
            json!({
                "project": project_path.to_string_lossy(),
                "model": "fake/model",
                "thinking": "high",
            }),
        )
        .expect("sessions.create");
    created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned()
}

fn wait_for_session_state(client: &mut DaemonClient, id: &str, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let listed = client
            .request("sessions.list", json!({}))
            .expect("sessions.list");
        if let Some(summary) = listed
            .as_array()
            .and_then(|rows| rows.iter().find(|summary| summary["id"] == id))
        {
            if summary["state"] == expected {
                return;
            }
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not reach `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn snapshot_session_ids(client: &mut DaemonClient) -> Vec<String> {
    let snapshot = client.state_snapshot().expect("state.snapshot");
    snapshot["sessions"]
        .as_array()
        .expect("snapshot sessions")
        .iter()
        .filter_map(|session| session["id"].as_str().map(str::to_owned))
        .collect()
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

fn app_config() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
}

fn tab_ids(app: &App) -> Vec<String> {
    app.session_tabs()
        .tabs()
        .iter()
        .map(|tab| tab.id.clone())
        .collect()
}

fn ui_state_path(env: &SandboxEnv) -> PathBuf {
    env.state_dir().join(UI_STATE_FILE)
}

fn temp_leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("read state dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') || name.contains(".tmp-"))
        .collect()
}

#[test]
fn tabs_order_active_and_stopped_tab_restore_after_gui_restart() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");
    let s2 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s2, "running");
    let s3 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s3, "running");

    let mut app1 = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app1.status().is_none(),
        "unexpected status after connecting: {:?}",
        app1.status()
    );
    let app1_order = tab_ids(&app1);
    assert_eq!(
        app1_order.len(),
        3,
        "tabs: {:?}",
        app1.session_tabs().tabs()
    );
    for id in [&s1, &s2, &s3] {
        assert!(
            app1_order.contains(id),
            "missing session {id} in tabs: {app1_order:?}"
        );
    }

    client
        .request("sessions.abort", json!({"session_id": s2}))
        .expect("sessions.abort");
    wait_for_session_state(&mut client, &s2, "stopped");
    let stopped = pump_until(&mut app1, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == s2 && tab.state == SessionState::Stopped)
    });
    assert!(
        stopped,
        "tab for {s2} did not become stopped: {:?}, status={:?}",
        app1.session_tabs().tabs(),
        app1.status()
    );
    assert!(
        tab_ids(&app1).contains(&s2),
        "stopped tab must remain open: {:?}",
        tab_ids(&app1)
    );

    let _ = app1.update(Message::ActivateTab(s1.clone()));
    assert!(
        app1.status().is_none(),
        "activating a live tab failed: {:?}",
        app1.status()
    );
    assert_eq!(app1.session_tabs().active(), Some(s1.as_str()));

    let state_path = ui_state_path(&env);
    let saved = ui_state::load(&state_path).expect("ui-state.json persisted");
    assert_eq!(saved.tabs, app1_order);
    assert_eq!(saved.active.as_deref(), Some(s1.as_str()));
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).expect("read ui-state.json"))
            .expect("ui-state json");
    assert_eq!(raw["version"], 1);
    assert!(
        temp_leftovers(&env.state_dir()).is_empty(),
        "temp leftovers: {:?}",
        temp_leftovers(&env.state_dir())
    );

    drop(app1);

    let s4 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s4, "running");

    let mut app2 = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app2.status().is_none(),
        "unexpected status after restart: {:?}",
        app2.status()
    );
    let restored = tab_ids(&app2);
    assert_eq!(restored.len(), 4, "tabs after restart: {restored:?}");
    assert_eq!(&restored[..3], &app1_order[..]);
    assert_eq!(restored[3], s4);
    assert_eq!(app2.session_tabs().active(), Some(s1.as_str()));

    let _ = app2.update(Message::ActivateTab(s2.clone()));
    assert!(
        app2.status().is_none(),
        "activating restored stopped tab failed: {:?}",
        app2.status()
    );
    let console = app2
        .session_console(&s2)
        .expect("restored stopped tab console");
    assert!(!console.alive, "stopped session console must not be alive");
    assert_eq!(console.state, SessionState::Stopped);

    drop(app2);
    drop(client);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn closed_tab_is_not_restored_on_next_start() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");
    let s2 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s2, "running");

    let mut app1 = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app1.status().is_none(),
        "connect failed: {:?}",
        app1.status()
    );
    assert!(tab_ids(&app1).contains(&s2));

    client
        .request("sessions.abort", json!({"session_id": s2}))
        .expect("sessions.abort");
    wait_for_session_state(&mut client, &s2, "stopped");
    let stopped = pump_until(&mut app1, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == s2 && tab.state == SessionState::Stopped)
    });
    assert!(stopped, "tab for {s2} did not become stopped");

    let _ = app1.update(Message::RequestCloseTab(s2.clone()));
    assert!(
        !tab_ids(&app1).contains(&s2),
        "closing stopped tab must remove it immediately: {:?}",
        tab_ids(&app1)
    );
    let saved = ui_state::load(&ui_state_path(&env)).expect("ui-state.json persisted");
    assert!(!saved.tabs.contains(&s2), "saved tabs: {:?}", saved.tabs);

    drop(app1);
    let app2 = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app2.status().is_none(),
        "restart failed: {:?}",
        app2.status()
    );
    let restored = tab_ids(&app2);
    assert!(
        restored.contains(&s1),
        "live tab must be restored: {restored:?}"
    );
    assert!(
        !restored.contains(&s2),
        "closed tab must not be restored: {restored:?}"
    );

    drop(app2);
    drop(client);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn unknown_saved_ids_are_pruned_and_stale_active_falls_back() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");
    let s2 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s2, "running");
    let snapshot_order = snapshot_session_ids(&mut client);
    assert_eq!(snapshot_order.len(), 2, "snapshot: {snapshot_order:?}");
    let fallback_active = snapshot_order[0].clone();
    let state_path = ui_state_path(&env);

    // Unknown ids and duplicate ids are pruned; the stale active falls back to a live tab.
    let state = UiState {
        tabs: vec!["ghost".to_owned(), s2.clone(), s2.clone(), s1.clone()],
        active: Some("ghost".to_owned()),
    };
    ui_state::save(&state_path, &state);
    let app = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app.status().is_none(),
        "unexpected status after restore: {:?}",
        app.status()
    );
    assert_eq!(tab_ids(&app), vec![s2.clone(), s1.clone()]);
    assert_eq!(
        app.session_tabs().active(),
        Some(fallback_active.as_str()),
        "stale active must fall back to a live tab"
    );
    let rewritten = ui_state::load(&state_path).expect("rewritten ui-state.json");
    assert_eq!(rewritten.tabs, vec![s2.clone(), s1.clone()]);
    assert_eq!(rewritten.active.as_deref(), Some(fallback_active.as_str()));
    let raw = fs::read_to_string(&state_path).expect("read rewritten ui-state.json");
    assert!(!raw.contains("ghost"), "stale id still persisted: {raw}");
    drop(app);

    // `active: null` keeps the saved order and still picks a valid active tab.
    let state = UiState {
        tabs: vec![s2.clone(), s1.clone()],
        active: None,
    };
    ui_state::save(&state_path, &state);
    let app = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app.status().is_none(),
        "unexpected status with null active: {:?}",
        app.status()
    );
    assert_eq!(tab_ids(&app), vec![s2.clone(), s1.clone()]);
    assert_eq!(
        app.session_tabs().active(),
        Some(fallback_active.as_str()),
        "null active must fall back to a live tab"
    );
    drop(app);

    // Minimal `{"version":1}` uses defaults: all live sessions in snapshot order.
    fs::write(&state_path, r#"{"version":1}"#).expect("write minimal ui-state.json");
    let app = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app.status().is_none(),
        "unexpected status with minimal state: {:?}",
        app.status()
    );
    assert_eq!(tab_ids(&app), snapshot_order);
    assert_eq!(app.session_tabs().active(), Some(fallback_active.as_str()));
    let rewritten = ui_state::load(&state_path).expect("rewritten minimal ui-state.json");
    assert_eq!(rewritten.tabs, snapshot_order);
    assert_eq!(rewritten.active.as_deref(), Some(fallback_active.as_str()));
    drop(app);

    drop(client);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn corrupt_or_future_version_state_falls_back_to_all_live_sessions() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();

    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");
    let s2 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s2, "running");

    let snapshot = client.state_snapshot().expect("state.snapshot");
    let expected: Vec<String> = snapshot["sessions"]
        .as_array()
        .expect("snapshot sessions")
        .iter()
        .filter_map(|session| session["id"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(expected.len(), 2, "snapshot sessions: {snapshot}");

    let state_path = ui_state_path(&env);
    for content in [
        "this is not json".to_owned(),
        r#"{"version":99,"tabs":["x"],"active":"x"}"#.to_owned(),
    ] {
        fs::write(&state_path, &content).expect("write invalid ui-state.json");
        let app = App::with_socket(socket_path.clone(), app_config());
        assert!(
            app.status().is_none(),
            "unexpected status with `{content}`: {:?}",
            app.status()
        );
        assert_eq!(
            tab_ids(&app),
            expected,
            "live sessions must open in snapshot order for `{content}`"
        );
        let healed = ui_state::load(&state_path).expect("healed ui-state.json");
        assert_eq!(healed.tabs, expected);
        assert_eq!(healed.active.as_deref(), Some(expected[0].as_str()));
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&state_path).expect("read healed ui-state.json"))
                .expect("healed ui-state json");
        assert_eq!(raw["version"], 1, "file must be healed to version 1");
        drop(app);
    }

    drop(client);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn pre_connect_state_is_untouched_until_daemon_connects_then_restored() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();
    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");
    let s2 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s2, "running");
    drop(client);
    shutdown_daemon(&socket_path, handle);
    let _ = fs::remove_file(&socket_path);

    let state_path = ui_state_path(&env);
    let custom = format!(
        "{{\n  \"version\": 1,\n  \"tabs\": [\"{s2}\", \"{s1}\"],\n  \"active\": \"{s2}\"\n}}\n"
    );
    fs::write(&state_path, &custom).expect("write custom ui-state.json");

    let mut app = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app.status().is_some(),
        "app must report the daemon unavailable while disconnected"
    );
    for _ in 0..5 {
        let _ = app.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fs::read(&state_path).expect("read ui-state.json while disconnected"),
        custom.as_bytes(),
        "disconnected app must leave ui-state.json byte-identical"
    );

    let (socket_path, handle) = start_daemon(&env);
    let restored = pump_until(&mut app, Duration::from_secs(8), |app| {
        app.status().is_none() && tab_ids(app) == vec![s2.clone(), s1.clone()]
    });
    assert!(
        restored,
        "late daemon connect did not restore saved state; status={:?}, tabs={:?}",
        app.status(),
        tab_ids(&app)
    );
    assert_eq!(app.session_tabs().active(), Some(s2.as_str()));
    let saved = ui_state::load(&state_path).expect("persisted ui-state.json");
    assert_eq!(saved.tabs, vec![s2.clone(), s1.clone()]);
    assert_eq!(saved.active.as_deref(), Some(s2.as_str()));

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn sessions_updated_and_state_events_leave_ui_state_byte_identical() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_path_buf();
    let s1 = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &s1, "running");

    let mut app = App::with_socket(socket_path.clone(), app_config());
    assert!(
        app.status().is_none(),
        "unexpected status after connect: {:?}",
        app.status()
    );
    assert_eq!(tab_ids(&app), vec![s1.clone()]);

    let state_path = ui_state_path(&env);
    let custom =
        format!("{{\n  \"version\": 1,\n  \"tabs\": [\"{s1}\"],\n  \"active\": \"{s1}\"\n}}\n");
    fs::write(&state_path, &custom).expect("write custom ui-state.json");

    client
        .request(
            "sessions.rename",
            json!({"session_id": s1, "name": "Renamed session"}),
        )
        .expect("sessions.rename");
    let renamed = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == s1 && tab.title == "Renamed session")
    });
    assert!(
        renamed,
        "sessions.updated title change did not reach the open tab: {:?}, status={:?}",
        app.session_tabs().tabs(),
        app.status()
    );
    assert_eq!(
        fs::read_to_string(&state_path).expect("read ui-state.json after rename"),
        custom,
        "sessions.updated must leave ui-state.json byte-identical"
    );

    client
        .request("sessions.abort", json!({"session_id": s1}))
        .expect("sessions.abort");
    wait_for_session_state(&mut client, &s1, "stopped");
    let stopped = pump_until(&mut app, Duration::from_secs(5), |app| {
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == s1 && tab.state == SessionState::Stopped)
    });
    assert!(
        stopped,
        "session.state event did not reach the open tab: {:?}, status={:?}",
        app.session_tabs().tabs(),
        app.status()
    );
    assert_eq!(
        fs::read_to_string(&state_path).expect("read ui-state.json after session.state"),
        custom,
        "session.state must leave ui-state.json byte-identical"
    );

    drop(app);
    drop(client);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn local_app_never_writes_ui_state() {
    let env = SandboxEnv::new();
    let mut app = App::local(app_config());

    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::ActivateTab("session-1".to_owned()));
    let _ = app.update(Message::RequestCloseTab("session-2".to_owned()));
    assert_eq!(tab_ids(&app), vec!["session-1".to_owned()]);

    assert!(
        !ui_state_path(&env).exists(),
        "local app must not write ui-state.json"
    );
    assert!(
        temp_leftovers(&env.state_dir()).is_empty(),
        "local app left temp files: {:?}",
        temp_leftovers(&env.state_dir())
    );
    drop(env);
}
