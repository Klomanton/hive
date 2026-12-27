//! Desktop notification logging and bar status.json tests for console sessions.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::*;
use hive_core::SessionState;
use hive_daemon::notify::StatusFile;
use hive_testkit::{subs_fixture, SandboxEnv};
use serde_json::json;

fn read_status(path: &Path) -> Option<StatusFile> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn wait_for_status(
    path: &Path,
    timeout: Duration,
    mut condition: impl FnMut(&StatusFile) -> bool,
) -> StatusFile {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = read_status(path) {
            if condition(&status) {
                return status;
            }
        }
        assert!(
            Instant::now() < deadline,
            "status.json at {} did not reach the expected state",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn read_log(env: &SandboxEnv) -> String {
    fs::read_to_string(env.data_dir().join("logs").join("hived.log")).unwrap_or_default()
}

fn wait_for_log(env: &SandboxEnv, needle: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if read_log(env).contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "log did not contain `{needle}`:\n{}",
            read_log(env)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn config_text(status_file: &Path, agent_dir: Option<&Path>) -> String {
    let mut text = format!("[bar]\nstatus_file = \"{}\"\n", status_file.display());
    if let Some(agent_dir) = agent_dir {
        text.push_str(&format!("[pi]\nagent_dir = \"{}\"\n", agent_dir.display()));
    }
    text
}

#[test]
fn exited_session_writes_status_json_with_stopped_state() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    let missing_agent = env.root().join("missing-agent");
    write_config(&env, &config_text(&status_file, Some(&missing_agent)));
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "0".to_owned()]);
    let mut conn = runtime.connect("status-basic");
    let project = tempfile::tempdir().expect("project tempdir");
    let project_name = project
        .path()
        .file_name()
        .expect("project dir name")
        .to_string_lossy()
        .into_owned();
    let id = create_session(
        &mut conn,
        &project.path().to_string_lossy(),
        json!({"name": "basic console"}),
    );
    wait_for_state(&mut conn, &id, "stopped");

    let status = wait_for_status(&status_file, WAIT, |status| {
        status
            .sessions
            .iter()
            .any(|session| session.id.as_str() == id && session.state == SessionState::Stopped)
    });
    assert!(status.updated_at > 0);
    assert_eq!(status.daemon.pid, std::process::id());
    assert_eq!(status.daemon.version, hive_ipc::DAEMON_VERSION);
    let session = status
        .sessions
        .iter()
        .find(|session| session.id.as_str() == id)
        .expect("session in status.json");
    assert_eq!(session.state, SessionState::Stopped);
    assert_eq!(session.project, project_name);
    assert_eq!(session.title, "basic console");
    assert!(session.since > 0);
    assert_eq!(status.counts.running, 0);
    assert_eq!(status.counts.waiting, 0);
    assert_eq!(status.counts.error, 0);
    assert_eq!(status.counts.queued, 0);
    assert!(status.subs.active.is_none());
    assert!(status.subs.fallback.is_none());
    assert_eq!(status.subs.checked_at, 0);

    runtime.shutdown();
    assert!(
        !runtime.socket_path.exists(),
        "socket must be removed on clean shutdown"
    );
}

#[test]
fn stopped_notifies_when_unfocused_and_focus_suppresses_active_session() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(
        &env,
        &format!(
            "{}\n[notifications]\non = [\"stopped\", \"error\"]\n",
            config_text(&status_file, None)
        ),
    );
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("notify-focus");
    let project = tempfile::tempdir().expect("project tempdir");
    let project_path = project.path().to_string_lossy().into_owned();

    let first_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_banner(&mut conn, &first_id);
    conn.call_ok("sessions.abort", json!({"session_id": first_id}));
    wait_for_state(&mut conn, &first_id, "stopped");
    let notification = format!("notification stopped session={first_id}");
    wait_for_log(&runtime.env, &notification, Duration::from_secs(5));

    let second_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_banner(&mut conn, &second_id);
    fs::write(
        runtime.env.state_dir().join("focus.json"),
        json!({"focused": true, "session": second_id}).to_string(),
    )
    .expect("write focus.json");
    conn.call_ok("sessions.abort", json!({"session_id": second_id}));
    wait_for_state(&mut conn, &second_id, "stopped");

    let suppressed = format!("notification stopped session={second_id}");
    assert!(
        !read_log(&runtime.env).contains(&suppressed),
        "focused active session must not notify:\n{}",
        read_log(&runtime.env)
    );
    let log = read_log(&runtime.env);
    assert!(
        log.contains(&notification),
        "first notification missing: {log}"
    );

    let status = wait_for_status(&status_file, Duration::from_secs(5), |status| {
        status.sessions.iter().any(|session| {
            session.id.as_str() == second_id && session.state == SessionState::Stopped
        })
    });
    assert!(!status.sessions.is_empty());
    runtime.shutdown();
}

#[test]
fn notify_test_writes_status_file() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &config_text(&status_file, None));
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("notify-test");

    assert!(
        !status_file.exists(),
        "status.json should not exist before any transition or notify.test"
    );
    let result = conn.call_ok("notify.test", json!({}));
    assert_eq!(result, json!({}));

    let status = wait_for_status(&status_file, Duration::from_secs(3), |_| true);
    assert!(status.updated_at > 0);
    assert_eq!(status.daemon.pid, std::process::id());
    assert_eq!(status.daemon.version, hive_ipc::DAEMON_VERSION);
    assert!(status.sessions.is_empty());
    wait_for_log(&runtime.env, "notification test", Duration::from_secs(2));
    runtime.shutdown();
}

#[test]
fn status_json_includes_subscriptions_from_agent_dir() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    write_config(&env, &config_text(&status_file, Some(&agent_dir)));
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("status-subs");
    conn.call_ok("notify.test", json!({}));

    let status = wait_for_status(&status_file, Duration::from_secs(3), |_| true);
    let active = status.subs.active.expect("active subscription");
    assert_eq!(active.provider, "opencode-go");
    assert_eq!(active.model, "deepseek-v4.1-flash");
    let fallback = status.subs.fallback.expect("fallback subscription");
    assert_eq!(fallback.provider, "qwen-token-plan-individual");
    assert_eq!(fallback.model, "deepseek-v4.1-flash-1017");
    assert_eq!(status.subs.checked_at, 1_764_999_000);
    runtime.shutdown();
}

#[test]
fn crashed_console_session_appears_in_status_json_with_error_state() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &config_text(&status_file, None));
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "3".to_owned()]);
    let mut conn = runtime.connect("status-crash");
    let project = tempfile::tempdir().expect("project tempdir");
    let id = create_session(
        &mut conn,
        &project.path().to_string_lossy(),
        json!({"initial_prompt": "Crash now"}),
    );
    wait_for_state(&mut conn, &id, "error");

    let status = wait_for_status(&status_file, WAIT, |status| {
        status.counts.error >= 1
            && status
                .sessions
                .iter()
                .any(|session| session.id.as_str() == id && session.state == SessionState::Error)
    });
    assert!(status.counts.error >= 1);
    let session = status
        .sessions
        .iter()
        .find(|session| session.id.as_str() == id)
        .expect("crashed session in status.json");
    assert_eq!(session.state, SessionState::Error);
    assert!(session.since > 0);
    runtime.shutdown();
}

#[test]
fn status_json_heartbeat_advances_updated_at_without_state_change() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &config_text(&status_file, None));
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("status-heartbeat");
    conn.call_ok("notify.test", json!({}));
    let initial = wait_for_status(&status_file, Duration::from_secs(3), |status| {
        status.updated_at > 0
    });
    let initial_updated_at = initial.updated_at;
    let started_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_secs();
    assert!(initial_updated_at > 0 && initial.daemon.pid == std::process::id());

    let deadline = Instant::now() + Duration::from_secs(8);
    let heartbeat = loop {
        if let Some(status) = read_status(&status_file) {
            if status.updated_at > initial_updated_at {
                break status;
            }
        }
        assert!(
            Instant::now() < deadline,
            "status.json at {} stayed at updated_at={initial_updated_at} (now {started_secs})",
            status_file.display()
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(heartbeat.updated_at > initial_updated_at);
    assert_eq!(heartbeat.daemon, initial.daemon);
    assert_eq!(heartbeat.counts, initial.counts);
    assert_eq!(heartbeat.sessions, initial.sessions);
    assert_eq!(heartbeat.subs, initial.subs);

    let raw = fs::read_to_string(&status_file).expect("read status.json after heartbeat");
    let parsed: StatusFile =
        serde_json::from_str(&raw).expect("status.json still parses with the spec schema");
    assert_eq!(parsed.updated_at, heartbeat.updated_at);
    runtime.shutdown();
}
