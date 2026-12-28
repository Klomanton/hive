//! Integration tests for pi's OSC 7501 Program Status Protocol consumed by the daemon.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::*;
use hive_core::SessionState;
use hive_daemon::notify::StatusFile;
use hive_ipc::{encode_bytes, Event};
use hive_testkit::SandboxEnv;
use serde_json::{json, Value};

fn config_text(status_file: &Path) -> String {
    format!("[bar]\nstatus_file = \"{}\"\n", status_file.display())
}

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

fn wait_for_log(env: &SandboxEnv, needle: &str, timeout: Duration) {
    let path = env.data_dir().join("logs").join("hived.log");
    let deadline = Instant::now() + timeout;
    loop {
        let log = fs::read_to_string(&path).unwrap_or_default();
        if log.contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "log at {} did not contain `{needle}`:\n{log}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn send_line(conn: &mut TestConn, id: &str, text: &str) {
    let data = encode_bytes(text.as_bytes());
    assert_eq!(
        conn.call_ok("sessions.input", json!({"session_id": id, "data": data})),
        json!({})
    );
}

fn send_status(conn: &mut TestConn, id: &str, command: &str) {
    send_line(conn, id, &format!("{command}\r"));
}

fn wait_for_state_event(subscriber: &mut TestConn, id: &str, state: &str) -> Event {
    loop {
        let event = subscriber.read_event();
        if event.event == "session.state"
            && event.data["session_id"] == id
            && event.data["state"] == state
        {
            return event;
        }
    }
}

fn wait_for_last_error(conn: &mut TestConn, id: &str, expected: &str) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        if let Some(row) = listed
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        {
            if row["last_error"] == expected {
                return row.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not record last_error `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn program_status_updates_state_events_and_status_file() {
    let env = SandboxEnv::new();
    let status_file = env.state_dir().join("status.json");
    write_config(&env, &config_text(&status_file));
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let argv_file = runtime.env.root().join("argv.jsonl");
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("program-status");
    let mut subscriber = runtime.connect("program-status-subscriber");
    subscriber.call_ok("events.subscribe", json!({}));
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();
    let id = create_session(
        &mut conn,
        &project_path,
        json!({"name": "program status session"}),
    );
    wait_for_state(&mut conn, &id, "running");
    wait_for_banner(&mut conn, &id);

    let records = wait_for_argv_record(&argv_file, WAIT, 1);
    assert_eq!(
        last_record(&records)["program_status"],
        "1",
        "spawned pi must receive PI_PROGRAM_STATUS=1"
    );

    // done -> waiting_user, with a session.state event and status.json counts/entry.
    send_status(&mut conn, &id, "status:done");
    let event = wait_for_state_event(&mut subscriber, &id, "waiting_user");
    assert_eq!(event.data["state"], "waiting_user");
    assert_eq!(
        wait_for_state(&mut conn, &id, "waiting_user")["state"],
        "waiting_user"
    );
    let status = wait_for_status(&status_file, WAIT, |status| {
        status
            .sessions
            .iter()
            .any(|session| session.id.as_str() == id && session.state == SessionState::WaitingUser)
    });
    assert_eq!(status.counts.waiting, 1);
    assert_eq!(status.counts.running, 0);
    let entry = status
        .sessions
        .iter()
        .find(|session| session.id.as_str() == id)
        .expect("session in status.json");
    assert_eq!(entry.state, SessionState::WaitingUser);
    assert_eq!(entry.title, "program status session");

    // The OSC 7501 `done` -> waiting_user transition notifies (unfocused by default).
    let notification = format!("notification waiting_user session={id}");
    wait_for_log(&runtime.env, &notification, WAIT);

    // working -> running.
    send_status(&mut conn, &id, "status:working");
    wait_for_state_event(&mut subscriber, &id, "running");
    assert_eq!(
        wait_for_state(&mut conn, &id, "running")["state"],
        "running"
    );
    let status = wait_for_status(&status_file, WAIT, |status| {
        status
            .sessions
            .iter()
            .any(|session| session.id.as_str() == id && session.state == SessionState::Running)
    });
    assert_eq!(status.counts.running, 1);
    assert_eq!(status.counts.waiting, 0);

    // idle -> idle.
    send_status(&mut conn, &id, "status:idle");
    wait_for_state_event(&mut subscriber, &id, "idle");
    assert_eq!(wait_for_state(&mut conn, &id, "idle")["state"], "idle");
    wait_for_status(&status_file, WAIT, |status| {
        status
            .sessions
            .iter()
            .any(|session| session.id.as_str() == id && session.state == SessionState::Idle)
    });

    // blocked -> waiting_user.
    send_status(&mut conn, &id, "status:blocked");
    wait_for_state_event(&mut subscriber, &id, "waiting_user");
    assert_eq!(
        wait_for_state(&mut conn, &id, "waiting_user")["state"],
        "waiting_user"
    );
    wait_for_status(&status_file, WAIT, |status| {
        status.counts.waiting == 1
            && status.sessions.iter().any(|session| {
                session.id.as_str() == id && session.state == SessionState::WaitingUser
            })
    });

    // error with message -> waiting_user and summary.last_error == "boom".
    send_status(&mut conn, &id, "status:error:boom");
    let summary = wait_for_last_error(&mut conn, &id, "boom");
    assert_eq!(summary["state"], "waiting_user");
    assert_eq!(summary["last_error"], "boom");

    // clear is ignored; synchronize with a following echo marker so the line was processed.
    send_line(&mut conn, &id, "status:clear\recho:clear-processed\r");
    wait_for_terminal_output(&mut conn, &id, "echo:clear-processed");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(session_state(&mut conn, &id), "waiting_user");

    runtime.shutdown();
}

#[test]
fn late_program_status_after_close_or_abort_does_not_resurrect_terminal_state() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("program-status-terminal");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let close_id = create_session(&mut conn, &project_path, json!({"name": "close race"}));
    wait_for_banner(&mut conn, &close_id);
    send_line(&mut conn, &close_id, "status:working\r");
    conn.call_ok(
        "sessions.close",
        json!({"session_id": close_id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &close_id, "stopped");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(session_state(&mut conn, &close_id), "stopped");

    let abort_id = create_session(&mut conn, &project_path, json!({"name": "abort race"}));
    wait_for_banner(&mut conn, &abort_id);
    send_line(&mut conn, &abort_id, "status:done\r");
    conn.call_ok("sessions.abort", json!({"session_id": abort_id}));
    wait_for_state(&mut conn, &abort_id, "stopped");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(session_state(&mut conn, &abort_id), "stopped");

    runtime.shutdown();
}
