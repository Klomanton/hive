//! Startup state tests against a real daemon: daemon projects are authoritative and only live
//! sessions are restored as tabs/sidebar rows.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use iced::advanced::widget::Tree;
use serde_json::{json, Value};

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

fn wait_for_session_state(client: &mut DaemonClient, id: &str, expected: &str) -> Value {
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
                return summary.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not reach `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn add_project(client: &mut DaemonClient, project_path: &Path) {
    client
        .projects_add(project_path)
        .expect("projects.add project fixture");
}

fn project_paths(list: &Value) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = list
        .as_array()
        .expect("projects array")
        .iter()
        .map(|project| PathBuf::from(project["path"].as_str().expect("project path")))
        .collect();
    paths.sort();
    paths
}

#[test]
fn startup_uses_daemon_projects_and_restores_only_live_sessions() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");

    let live_project = tempfile::tempdir().expect("live project");
    let historical_project = tempfile::tempdir().expect("historical project");
    add_project(&mut client, live_project.path());
    add_project(&mut client, historical_project.path());

    let live_id = create_session(&mut client, live_project.path());
    wait_for_session_state(&mut client, &live_id, "running");
    let historical_id = create_session(&mut client, historical_project.path());
    wait_for_session_state(&mut client, &historical_id, "running");
    client
        .request("sessions.abort", json!({"session_id": historical_id}))
        .expect("sessions.abort");
    wait_for_session_state(&mut client, &historical_id, "stopped");

    let daemon_projects = client
        .request("projects.list", json!({}))
        .expect("projects.list");

    // A git repository under a configured root must NOT be scanned while connected.
    let decoy_root = tempfile::tempdir().expect("decoy root");
    let decoy_repo = decoy_root.path().join("decoy-repo");
    fs::create_dir_all(decoy_repo.join(".git")).expect("create decoy git repo");
    let mut config = Config::default();
    config.general.project_roots = vec![decoy_root.path().to_string_lossy().into_owned()];

    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );
    assert!(
        !app.projects()
            .entries()
            .iter()
            .any(|entry| entry.path == decoy_repo),
        "connected project list must not include scanned decoy repos: {:?}",
        app.projects().entries()
    );
    let mut actual_paths: Vec<PathBuf> = app
        .projects()
        .entries()
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    actual_paths.sort();
    assert_eq!(actual_paths, project_paths(&daemon_projects));
    for entry in app.projects().entries() {
        let project = daemon_projects
            .as_array()
            .expect("projects array")
            .iter()
            .find(|project| project["path"] == entry.path.to_string_lossy().as_ref())
            .expect("daemon project for entry");
        assert_eq!(entry.name, project["name"].as_str().expect("project name"));
        assert_eq!(
            entry.valid,
            project["valid"].as_bool().expect("project valid")
        );
        assert_eq!(entry.last_used_at, project["last_used"].as_i64());
    }
    assert_eq!(
        app.selected_project(),
        app.projects()
            .entries()
            .first()
            .map(|entry| entry.path.as_path())
    );

    assert!(
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == live_id),
        "live session must be restored as an open tab: {:?}",
        app.session_tabs().tabs()
    );
    assert!(
        !app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == historical_id),
        "historical session must not be restored as a tab: {:?}",
        app.session_tabs().tabs()
    );
    assert!(
        app.project_sessions()
            .sessions_for(live_project.path())
            .iter()
            .any(|tab| tab.id == live_id),
        "live session must appear in its sidebar project group"
    );
    assert!(
        app.project_sessions()
            .sessions_for(historical_project.path())
            .is_empty(),
        "historical session must not appear in sidebar session groups: {:?}",
        app.project_sessions()
            .sessions_for(historical_project.path())
    );
    assert_eq!(app.project_sessions().project_count(), 1);

    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(
            1 + tree.children.len() > 0,
            "app view must render headlessly"
        );
    }

    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    assert!(
        app.history()
            .entries()
            .iter()
            .any(|entry| entry.id.as_str() == historical_id),
        "historical session must remain available on the History page: {:?}",
        app.history().entries()
    );

    drop(app);
    let _ = client.request("sessions.abort", json!({"session_id": live_id}));
    drop(client);
    shutdown_daemon(&socket_path, handle);
}

#[test]
fn remove_project_persists_in_daemon_and_cascades_historical_sessions() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");

    let project = tempfile::tempdir().expect("project tempdir");
    let project_path = project.path().to_path_buf();
    let project_str = project_path.to_string_lossy().into_owned();
    add_project(&mut client, &project_path);
    let historical_id = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &historical_id, "running");
    client
        .request("sessions.abort", json!({"session_id": historical_id}))
        .expect("sessions.abort");
    wait_for_session_state(&mut client, &historical_id, "stopped");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );
    assert!(app
        .projects()
        .entries()
        .iter()
        .any(|entry| entry.path == project_path));
    assert!(!app
        .session_tabs()
        .tabs()
        .iter()
        .any(|tab| tab.id == historical_id));

    let _ = app.update(Message::RemoveProject(project_path.clone()));
    assert!(
        app.status().is_none(),
        "removing a project with only historical sessions must succeed: {:?}",
        app.status()
    );
    assert!(
        !app.projects()
            .entries()
            .iter()
            .any(|entry| entry.path == project_path),
        "removed project must disappear from the UI list"
    );
    assert_eq!(app.selected_project(), None);

    let listed = client
        .request("projects.list", json!({}))
        .expect("projects.list");
    assert!(
        !project_paths(&listed).contains(&project_path),
        "removed project must stay removed in the daemon: {listed}"
    );
    let sessions = client
        .request("sessions.list", json!({"project": project_str}))
        .expect("sessions.list");
    assert_eq!(
        sessions,
        json!([]),
        "stored sessions of the removed project must be cascade-deleted"
    );

    let fresh = App::with_socket(socket_path.clone(), Config::default());
    assert!(
        !fresh
            .projects()
            .entries()
            .iter()
            .any(|entry| entry.path == project_path),
        "fresh app after reconnect must not resurrect the removed project"
    );
    assert!(!fresh
        .session_tabs()
        .tabs()
        .iter()
        .any(|tab| tab.id == historical_id));

    drop(fresh);
    drop(app);
    drop(client);
    shutdown_daemon(&socket_path, handle);
}

#[test]
fn remove_project_with_live_session_reports_conflict_and_keeps_project() {
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let mut client = DaemonClient::connect(&socket_path).expect("connect client");

    let project = tempfile::tempdir().expect("project tempdir");
    let project_path = project.path().to_path_buf();
    add_project(&mut client, &project_path);
    let live_id = create_session(&mut client, &project_path);
    wait_for_session_state(&mut client, &live_id, "running");

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(app
        .projects()
        .entries()
        .iter()
        .any(|entry| entry.path == project_path));
    assert!(app
        .session_tabs()
        .tabs()
        .iter()
        .any(|tab| tab.id == live_id));

    let _ = app.update(Message::RemoveProject(project_path.clone()));
    let status = app
        .status()
        .expect("daemon conflict must surface a status error");
    assert!(
        status.contains("project has active sessions"),
        "unexpected status: {status:?}"
    );
    assert!(
        app.projects()
            .entries()
            .iter()
            .any(|entry| entry.path == project_path),
        "project must remain listed after a rejected removal"
    );
    assert!(
        app.session_tabs()
            .tabs()
            .iter()
            .any(|tab| tab.id == live_id),
        "live session tab must remain open after a rejected removal"
    );

    let listed = client
        .request("projects.list", json!({}))
        .expect("projects.list");
    assert!(
        project_paths(&listed).contains(&project_path),
        "daemon must keep the project after conflict: {listed}"
    );
    let sessions = client
        .request(
            "sessions.list",
            json!({"project": project_path.to_string_lossy()}),
        )
        .expect("sessions.list");
    assert!(
        sessions
            .as_array()
            .expect("sessions array")
            .iter()
            .any(|session| session["id"] == live_id.as_str()),
        "daemon must keep the live session after conflict: {sessions}"
    );

    drop(app);
    let _ = client.request("sessions.abort", json!({"session_id": live_id}));
    drop(client);
    shutdown_daemon(&socket_path, handle);
}
