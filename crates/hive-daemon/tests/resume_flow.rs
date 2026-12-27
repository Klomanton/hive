//! Console session close/resume tests.

mod common;

use std::time::Duration;

use common::*;
use hive_ipc::ErrorCode;
use hive_testkit::SandboxEnv;
use serde_json::json;

#[test]
fn close_then_resume_preserves_history_row_and_messages_compat() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("resume-history");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({"initial_prompt": "Hello"}));
    wait_for_state(&mut conn, &id, "running");
    wait_for_banner(&mut conn, &id);

    let messages = conn.call_ok("sessions.messages", json!({"session_id": id}));
    assert_eq!(messages, json!({"messages": []}));

    assert_eq!(
        conn.call_ok(
            "sessions.close",
            json!({"session_id": id, "kill_process": true}),
        ),
        json!({})
    );
    wait_for_state(&mut conn, &id, "stopped");

    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list array");
    assert_eq!(rows.len(), 1, "closed session row must be kept: {listed}");
    assert_eq!(rows[0]["id"], id.as_str());
    assert_eq!(rows[0]["state"], "stopped");

    let resumed = conn.call_ok("sessions.resume", json!({"session_id": id}));
    assert_eq!(resumed["id"], id.as_str());
    assert_eq!(resumed["state"], "running");
    wait_for_banner(&mut conn, &id);

    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list array");
    assert_eq!(rows.len(), 1, "resume must not duplicate history: {listed}");
    assert_eq!(rows[0]["id"], id.as_str());

    let messages = conn.call_ok("sessions.messages", json!({"session_id": id}));
    assert_eq!(messages, json!({"messages": []}));

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn resume_unknown_session_is_not_found() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("resume-unknown");

    let response = conn.call("sessions.resume", json!({"session_id": "missing-session"}));
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected not_found error, got {response:?}"));
    assert_eq!(error.code, ErrorCode::NotFound);
    runtime.shutdown();
}

const RESUME_RACE_ITERATIONS: usize = 8;

#[test]
fn close_kill_then_immediate_resume_survives_stale_old_process_exit() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("resume-race");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();

    let mut ids = Vec::new();
    for iteration in 0..RESUME_RACE_ITERATIONS {
        let id = create_session(&mut conn, &project_path, json!({}));
        ids.push(id.clone());
        wait_for_state(&mut conn, &id, "running");
        wait_for_banner(&mut conn, &id);

        conn.call_ok(
            "sessions.close",
            json!({"session_id": id, "kill_process": true}),
        );
        let resumed = conn.call_ok("sessions.resume", json!({"session_id": id}));
        assert_eq!(
            resumed["id"],
            id.as_str(),
            "iteration {iteration}: resume returned wrong session: {resumed}"
        );
        wait_for_state(&mut conn, &id, "running");
        wait_for_banner(&mut conn, &id);

        // Give any stale Exited update from the old process time to arrive.
        std::thread::sleep(Duration::from_millis(40));

        let messages = conn.call_ok("sessions.messages", json!({"session_id": id}));
        assert_eq!(
            messages,
            json!({"messages": []}),
            "iteration {iteration}: resumed session disappeared"
        );
        let response = conn.call(
            "sessions.prompt",
            json!({"session_id": id, "text": "Hello again"}),
        );
        assert!(
            response.is_ok(),
            "iteration {iteration}: prompt on resumed session failed: {:?}",
            response.error
        );
        wait_for_terminal_output(&mut conn, &id, "echo:Hello again");

        assert_eq!(
            conn.call_ok(
                "sessions.close",
                json!({"session_id": id, "kill_process": true}),
            ),
            json!({}),
            "iteration {iteration}: final close failed"
        );
    }

    for id in &ids {
        assert!(
            wait_until(Duration::from_secs(3), || matching_processes(id).is_empty()),
            "console process for {id} survived sessions.close: {:?}",
            matching_processes(id)
        );
    }
    runtime.shutdown();
}

#[test]
fn resume_uses_stored_session_file_when_it_exists() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let argv_file = runtime.env.root().join("argv.jsonl");
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("resume-session-file");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();

    let id = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &id, "running");
    wait_for_banner(&mut conn, &id);
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");

    let session_file = runtime.env.root().join("legacy-session.jsonl");
    std::fs::write(&session_file, b"{}\n").expect("write session file");
    {
        let store = hive_store::Store::open(runtime.env.db_file()).expect("open store");
        let mut summary = store
            .session(&hive_core::SessionId::new(id.clone()))
            .expect("read session")
            .expect("session row");
        summary.pi_session_file = Some(session_file.clone());
        store.update_session(&summary).expect("update session file");
    }

    conn.call_ok("sessions.resume", json!({"session_id": id}));
    wait_for_state(&mut conn, &id, "running");
    let records = wait_for_argv_record(&argv_file, WAIT, 2);
    let record = last_record(&records);
    assert_eq!(
        arg_value(record, "--session").as_deref(),
        Some(session_file.to_string_lossy().as_ref()),
        "legacy session file must be passed via --session: {record}"
    );
    assert!(arg_value(record, "--session-id").is_none());
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}
