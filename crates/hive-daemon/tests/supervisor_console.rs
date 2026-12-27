//! Regression tests for the console supervisor: waiter/reader independence and fast exits.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::*;
use hive_core::SessionId;
use hive_daemon::supervisor::{self, ConsoleSpawn};
use hive_testkit::SandboxEnv;
use serde_json::json;

fn write_script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod script");
    path
}

fn spawn_spec(binary: std::path::PathBuf, cwd: &Path, id: &str) -> ConsoleSpawn {
    ConsoleSpawn {
        binary,
        cwd: cwd.to_path_buf(),
        session_id: SessionId::new(id.to_owned()),
        session_file: None,
        name: None,
        model: None,
        thinking: None,
        preset: None,
        session_dir: None,
        extra_args: Vec::new(),
        initial_prompt: None,
    }
}

#[test]
fn waiter_on_closed_stdio_does_not_block_snapshot_or_kill() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(
        dir.path(),
        "closed-stdio.sh",
        "exec 0<&- 1>&- 2>&-\nsleep 60",
    );
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let session = supervisor::start(spawn_spec(script, dir.path(), "supervisor-stdio"))
        .expect("start console");
    supervisor::start_io(&session, tx).expect("start io");
    // Let the reader hit EOF and the waiter enter its wait path.
    std::thread::sleep(Duration::from_millis(200));

    let (snap_tx, snap_rx) = mpsc::channel();
    let snap_session = std::sync::Arc::clone(&session);
    let snap_thread = std::thread::spawn(move || {
        let snapshot = snap_session.snapshot();
        let _ = snap_tx.send(snapshot);
    });
    let snapshot = snap_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("snapshot hung behind waiter");
    assert_eq!(snapshot.2, supervisor::DEFAULT_COLS);
    assert_eq!(snapshot.3, supervisor::DEFAULT_ROWS);
    snap_thread.join().expect("snapshot thread");

    let (kill_tx, kill_rx) = mpsc::channel();
    let kill_session = std::sync::Arc::clone(&session);
    let kill_thread = std::thread::spawn(move || {
        let _ = kill_tx.send(kill_session.kill());
    });
    kill_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("kill hung behind waiter")
        .expect("kill result");
    kill_thread.join().expect("kill thread");

    let (alive_tx, alive_rx) = mpsc::channel();
    let alive_session = std::sync::Arc::clone(&session);
    let alive_thread = std::thread::spawn(move || {
        let _ = alive_tx.send(alive_session.is_alive());
    });
    let alive = alive_rx
        .recv_timeout(Duration::from_secs(4))
        .expect("is_alive hung behind waiter");
    alive_thread.join().expect("is_alive thread");
    assert!(!alive);
}

#[test]
fn grandchild_holding_pty_open_ends_leader_and_is_reaped() {
    let env = SandboxEnv::new();
    let script_dir = tempfile::tempdir().expect("script dir");
    let pid_file = script_dir.path().join("child.pid");
    let script = write_script(
        script_dir.path(),
        "grandchild.sh",
        &format!("sleep 60 &\necho $! > '{}'\nexit 0", pid_file.display()),
    );
    let mut runtime = DaemonRuntime::start_with_pi(env, script, Vec::new());
    let mut conn = runtime.connect("grandchild-client");
    let project = tempfile::tempdir().expect("project");
    let id = create_session(&mut conn, &project.path().to_string_lossy(), json!({}));
    let summary = wait_for_state(&mut conn, &id, "stopped");
    assert_eq!(summary["state"], "stopped");
    assert!(
        wait_until(WAIT, || pid_file.exists()
            && !std::fs::read_to_string(&pid_file)
                .unwrap_or_default()
                .trim()
                .is_empty()),
        "grandchild pid file was not written"
    );
    let child_pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("read child pid")
        .trim()
        .parse()
        .expect("parse child pid");
    assert!(
        wait_until(WAIT, || !Path::new(&format!("/proc/{child_pid}")).exists()),
        "grandchild {child_pid} holding the PTY survived leader exit"
    );
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["alive"], false);
    assert_eq!(snapshot["state"], "stopped");
    runtime.shutdown();
}

#[test]
fn rapid_exit_sessions_do_not_leak_slots_or_overwrite_terminal_state() {
    let env = SandboxEnv::new();
    write_config(&env, "[general]\nmax_concurrent_sessions = 1\n");
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "0".to_owned()]);
    let mut conn = runtime.connect("rapid-exit");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();
    for attempt in 0..8 {
        let id = create_session(
            &mut conn,
            &project_path,
            json!({"name": format!("fast {attempt}")}),
        );
        let summary = wait_for_state(&mut conn, &id, "stopped");
        assert_eq!(summary["state"], "stopped", "attempt {attempt}");
        assert!(
            summary["last_error"].is_null(),
            "attempt {attempt}: {}",
            summary["last_error"]
        );
    }
    let listed = conn.call_ok("sessions.list", json!({}));
    for row in listed.as_array().expect("sessions list") {
        assert_eq!(row["state"], "stopped", "stale row: {row}");
    }
    runtime.shutdown();
}

#[test]
fn spawn_failure_marks_store_row_error_with_last_error() {
    let env = SandboxEnv::new();
    write_config(&env, "[general]\nmax_concurrent_sessions = 1\n");
    let missing = env.root().join("definitely-missing-pi");
    let mut runtime = DaemonRuntime::start_with_pi(env, missing, Vec::new());
    let mut conn = runtime.connect("spawn-error");
    let project = tempfile::tempdir().expect("project");
    let response = conn.call(
        "sessions.create",
        json!({"project": project.path().to_string_lossy(), "model": "fake/model", "thinking": "high"}),
    );
    assert!(response.error.is_some(), "spawn must fail: {response:?}");
    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list");
    assert_eq!(rows.len(), 1, "rows = {rows:?}");
    assert_eq!(rows[0]["state"], "error", "row = {}", rows[0]);
    let last_error = rows[0]["last_error"].as_str().unwrap_or_default();
    assert!(
        last_error.contains("cannot spawn pi"),
        "last_error = {last_error:?}"
    );
    // The failed spawn must release its concurrency slot so another create is attempted.
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let response = conn.call(
            "sessions.create",
            json!({"project": project.path().to_string_lossy(), "model": "fake/model", "thinking": "high"}),
        );
        if response.error.is_none() {
            panic!("missing binary should never spawn successfully");
        }
        let listed = conn.call_ok("sessions.list", json!({}));
        let rows = listed.as_array().expect("sessions list");
        if rows.len() >= 2 {
            assert!(
                rows.iter().all(|row| row["state"] == "error"),
                "rows = {rows:?}"
            );
            break;
        }
        if Instant::now() >= deadline {
            panic!("second create never ran: {rows:?}");
        }
    }
    runtime.shutdown();
}

#[test]
fn supervisor_start_returns_before_io_and_reports_exit_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(dir.path(), "exit-7.sh", "exit 7");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let session = supervisor::start(spawn_spec(script, dir.path(), "supervisor-exit"))
        .expect("start console");
    supervisor::start_io(&session, tx).expect("start io");
    let deadline = Instant::now() + WAIT;
    let mut exits = 0;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(hive_daemon::supervisor::Update::Exited { code, signal, .. }) => {
                exits += 1;
                assert_eq!(code, Some(7));
                assert_eq!(signal, None);
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
        if exits > 0 {
            std::thread::sleep(Duration::from_millis(100));
            while rx.try_recv().is_ok() {}
            break;
        }
    }
    assert_eq!(exits, 1);
}
