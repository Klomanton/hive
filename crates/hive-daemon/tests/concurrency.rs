//! Concurrency limit, queueing and slot-release tests for console sessions.

mod common;

use std::collections::HashMap;
use std::fs;
use std::time::{Duration, Instant};

use common::*;
use hive_ipc::ErrorCode;
use hive_testkit::SandboxEnv;
use serde_json::{json, Value};

fn occupies_slot(state: &str) -> bool {
    matches!(
        state,
        "starting" | "idle" | "running" | "waiting_user" | "compacting"
    )
}

fn session_state_of(session: &Value) -> &str {
    session["state"].as_str().unwrap_or_default()
}

fn write_limit_config(env: &SandboxEnv, max: u32, status_file: Option<&std::path::Path>) {
    let mut text = format!("[general]\nmax_concurrent_sessions = {max}\n");
    if let Some(status_file) = status_file {
        text.push_str(&format!(
            "[bar]\nstatus_file = \"{}\"\n",
            status_file.display()
        ));
    }
    write_config(env, &text);
}

#[test]
fn concurrency_limit_queues_extra_sessions_and_starts_them_after_slot_frees() {
    let env = SandboxEnv::new();
    let project = env.root().join("project");
    fs::create_dir_all(&project).expect("create project");
    write_limit_config(&env, 2, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("concurrency-limit");
    let project_path = project.to_string_lossy().into_owned();

    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(create_session(&mut conn, &project_path, json!({})));
    }

    let listed = conn.call_ok("sessions.list", json!({}));
    let sessions = listed.as_array().expect("sessions list");
    assert_eq!(sessions.len(), 3);
    let active_slots = sessions
        .iter()
        .filter(|session| occupies_slot(session_state_of(session)))
        .count();
    assert_eq!(active_slots, 2, "exactly two sessions hold slots: {listed}");
    let queued: Vec<&Value> = sessions
        .iter()
        .filter(|session| session_state_of(session) == "queued")
        .collect();
    assert_eq!(queued.len(), 1, "third session must be queued: {listed}");
    let queued_id = queued[0]["id"].as_str().expect("queued id").to_owned();

    let snapshot = conn.call_ok("state.snapshot", json!({}));
    assert_eq!(snapshot["counts"]["queued"], 1);

    let running_id = sessions
        .iter()
        .find(|session| {
            session_state_of(session) == "running" && session["id"] != queued_id.as_str()
        })
        .map(|session| session["id"].as_str().expect("running id").to_owned())
        .expect("one running session");
    wait_for_banner(&mut conn, &running_id);

    conn.call_ok("sessions.abort", json!({"session_id": running_id}));
    wait_for_state(&mut conn, &queued_id, "running");
    wait_for_banner(&mut conn, &queued_id);

    let listed = conn.call_ok("sessions.list", json!({}));
    let sessions = listed.as_array().expect("sessions list");
    let active_slots = sessions
        .iter()
        .filter(|session| occupies_slot(session_state_of(session)))
        .count();
    assert!(active_slots <= 2, "concurrency limit exceeded: {listed}");

    // Replay retained events and verify the limit was never exceeded at any transition.
    let latest_seq = conn.call_ok("state.snapshot", json!({}))["seq"]
        .as_u64()
        .expect("latest seq");
    let mut subscriber = runtime.connect("concurrency-replay");
    subscriber.call_ok("events.subscribe", json!({"since": 0}));
    let mut states: HashMap<String, String> = HashMap::new();
    let mut max_slots = 0usize;
    let mut saw_queued_started = false;
    for _ in 0..latest_seq {
        let event = subscriber.read_event();
        assert_ne!(event.event, "session.output", "ephemeral event in replay");
        if event.event != "session.state" {
            continue;
        }
        let session_id = event.data["session_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let state = event.data["state"].as_str().unwrap_or_default().to_owned();
        if session_id == queued_id && state == "running" {
            saw_queued_started = true;
        }
        states.insert(session_id, state);
        let active_slots = states.values().filter(|state| occupies_slot(state)).count();
        max_slots = max_slots.max(active_slots);
    }
    assert!(saw_queued_started, "queued session never started in replay");
    assert!(
        max_slots <= 2,
        "event stream observed {max_slots} sessions holding slots simultaneously"
    );

    for id in &ids {
        let listed = conn.call_ok("sessions.list", json!({}));
        let state = listed
            .as_array()
            .expect("sessions")
            .iter()
            .find(|session| session["id"] == id.as_str())
            .map(session_state_of)
            .unwrap_or_default()
            .to_owned();
        if !matches!(state.as_str(), "stopped" | "error" | "done") {
            let _ = conn.call("sessions.abort", json!({"session_id": id}));
        }
    }
    runtime.shutdown();
}

#[test]
fn aborting_running_session_releases_slot_and_starts_queued() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 1, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("abort-slot");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &first, "running");
    let second = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &second, "queued");

    assert_eq!(
        conn.call_ok("sessions.abort", json!({"session_id": first}))["state"],
        "stopped"
    );
    wait_for_state(&mut conn, &second, "running");
    wait_for_banner(&mut conn, &second);
    conn.call_ok("sessions.abort", json!({"session_id": second}));
    runtime.shutdown();
}

#[test]
fn prompt_on_queued_or_stopped_session_is_rejected() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 1, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("prompt-queued");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &first, "running");
    let second = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &second, "queued");

    let response = conn.call(
        "sessions.prompt",
        json!({"session_id": second, "text": "wait"}),
    );
    let error = response.error.as_ref().expect("queued prompt must fail");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("queued"),
        "message = {}",
        error.message
    );

    conn.call_ok("sessions.abort", json!({"session_id": first}));
    wait_for_state(&mut conn, &first, "stopped");
    let response = conn.call(
        "sessions.prompt",
        json!({"session_id": first, "text": "gone"}),
    );
    let error = response.error.as_ref().expect("stopped prompt must fail");
    assert_eq!(error.code, ErrorCode::InvalidRequest);

    wait_for_state(&mut conn, &second, "running");
    conn.call_ok("sessions.abort", json!({"session_id": second}));
    runtime.shutdown();
}

#[test]
fn resume_is_rejected_when_limit_is_full_and_succeeds_after_slot_frees() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 1, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("resume-limit");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &first, "running");
    conn.call_ok(
        "sessions.close",
        json!({"session_id": first, "kill_process": true}),
    );
    wait_for_state(&mut conn, &first, "stopped");

    let second = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &second, "running");

    let response = conn.call("sessions.resume", json!({"session_id": first}));
    let error = response.error.as_ref().expect("resume must fail when full");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("concurrency limit"),
        "unexpected message: {}",
        error.message
    );
    wait_for_state(&mut conn, &first, "stopped");

    conn.call_ok("sessions.abort", json!({"session_id": second}));
    let resumed = conn.call_ok("sessions.resume", json!({"session_id": first}));
    assert_eq!(resumed["id"], first.as_str());
    wait_for_state(&mut conn, &first, "running");
    conn.call_ok("sessions.abort", json!({"session_id": first}));
    runtime.shutdown();
}

#[test]
fn closing_queued_session_marks_stopped_and_never_spawns() {
    let env = SandboxEnv::new();
    let status_path = env.state_dir().join("status.json");
    write_limit_config(&env, 1, Some(&status_path));
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("close-queued");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &first, "running");
    let second = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &second, "queued");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": second, "kill_process": false}),
    );
    wait_for_state(&mut conn, &second, "stopped");

    let deadline = Instant::now() + WAIT;
    loop {
        let status: Option<hive_daemon::notify::StatusFile> = fs::read_to_string(&status_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        if status.is_some_and(|status| {
            status
                .sessions
                .iter()
                .any(|session| session.id.as_str() == second && session.state.as_str() == "stopped")
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "closed queued session missing as stopped from bar status"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    conn.call_ok("sessions.abort", json!({"session_id": first}));
    std::thread::sleep(Duration::from_millis(200));
    wait_for_state(&mut conn, &second, "stopped");
    assert!(
        matching_processes(&second).is_empty(),
        "closed queued session must never spawn"
    );
    runtime.shutdown();
}

#[test]
fn settings_apply_raising_limit_starts_queued_sessions_without_restart() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 1, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("settings-raise");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let a = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &a, "running");
    let b = create_session(&mut conn, &project_path, json!({}));
    let c = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &b, "queued");
    wait_for_state(&mut conn, &c, "queued");

    let applied = conn.call_ok("settings.apply", json!({"max_concurrent_sessions": 3}));
    assert_eq!(applied, json!({"max_concurrent_sessions": 3}));

    wait_for_state(&mut conn, &b, "running");
    wait_for_state(&mut conn, &c, "running");
    let listed = conn.call_ok("sessions.list", json!({}));
    let active_slots = listed
        .as_array()
        .expect("sessions list")
        .iter()
        .filter(|session| occupies_slot(session_state_of(session)))
        .count();
    assert_eq!(active_slots, 3, "three sessions must hold slots: {listed}");

    for id in [&a, &b, &c] {
        conn.call_ok("sessions.abort", json!({"session_id": id}));
    }
    runtime.shutdown();
}

#[test]
fn settings_apply_lowering_limit_keeps_running_sessions_and_queues_new_ones() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 2, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("settings-lower");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let a = create_session(&mut conn, &project_path, json!({}));
    let b = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &a, "running");
    wait_for_state(&mut conn, &b, "running");

    let applied = conn.call_ok("settings.apply", json!({"max_concurrent_sessions": 1}));
    assert_eq!(applied, json!({"max_concurrent_sessions": 1}));

    let listed = conn.call_ok("sessions.list", json!({}));
    let sessions = listed.as_array().expect("sessions list");
    for id in [&a, &b] {
        let session = sessions
            .iter()
            .find(|session| session["id"] == id.as_str())
            .expect("running session still listed");
        assert_eq!(session_state_of(session), "running");
        assert!(occupies_slot(session_state_of(session)));
    }

    let c = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &c, "queued");

    for id in [&a, &b] {
        conn.call_ok("sessions.abort", json!({"session_id": id}));
    }
    runtime.shutdown();
}

#[test]
fn settings_apply_rejects_zero_and_keeps_the_old_limit() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 1, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("settings-zero");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let response = conn.call("settings.apply", json!({"max_concurrent_sessions": 0}));
    let error = response.error.as_ref().expect("zero limit must fail");
    assert_eq!(error.code, ErrorCode::InvalidRequest);

    let a = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &a, "running");
    let b = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &b, "queued");

    conn.call_ok("sessions.abort", json!({"session_id": a}));
    runtime.shutdown();
}

#[test]
fn settings_apply_with_empty_queue_is_a_noop() {
    let env = SandboxEnv::new();
    write_limit_config(&env, 2, None);
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("settings-noop");

    let applied = conn.call_ok("settings.apply", json!({"max_concurrent_sessions": 5}));
    assert_eq!(applied, json!({"max_concurrent_sessions": 5}));

    let snapshot = conn.call_ok("state.snapshot", json!({}));
    assert_eq!(snapshot["counts"]["queued"], 0);
    let listed = conn.call_ok("sessions.list", json!({}));
    assert_eq!(listed, json!([]));

    runtime.shutdown();
}
