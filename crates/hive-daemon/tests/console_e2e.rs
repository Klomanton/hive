//! End-to-end console session tests over the daemon unix socket with fake-console.

mod common;

use std::time::Duration;

use common::*;
use hive_ipc::{decode_bytes, encode_bytes, ErrorCode};
use hive_testkit::{SandboxEnv, CONSOLE_BANNER};
use serde_json::json;

#[test]
fn create_session_streams_banner_and_ephemeral_output_without_replay_pollution() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut subscriber = runtime.connect("console-subscriber");
    subscriber.call_ok("events.subscribe", json!({}));

    let mut conn = runtime.connect("console-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();
    let id = create_session(
        &mut conn,
        &project_path,
        json!({"name": "Console session", "initial_prompt": "hello console"}),
    );
    let summary = wait_for_state(&mut conn, &id, "running");
    assert_eq!(summary["state"], "running");

    let data = wait_for_banner(&mut conn, &id);
    assert!(
        data.windows(2).any(|window| window == b"\x1b["),
        "raw ANSI escapes must be preserved: {:?}",
        String::from_utf8_lossy(&data)
    );
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["session_id"], id.as_str());
    assert_eq!(snapshot["state"], "running");
    assert_eq!(snapshot["alive"], true);
    assert_eq!(snapshot["cols"], 200);
    assert_eq!(snapshot["rows"], 50);
    assert!(snapshot["seq"].as_u64().unwrap_or(0) >= 1);

    let deadline = std::time::Instant::now() + WAIT;
    let mut saw_output = false;
    while std::time::Instant::now() < deadline {
        let event = subscriber.read_event();
        if event.event == "session.output" {
            assert_eq!(event.seq, None, "ephemeral output must not carry seq");
            assert_eq!(event.data["session_id"], id.as_str());
            assert!(event.data["seq"].as_u64().unwrap_or(0) >= 1);
            let chunk = decode_bytes(event.data["data"].as_str().expect("base64 data"))
                .expect("valid base64");
            if String::from_utf8_lossy(&chunk).contains(CONSOLE_BANNER) {
                saw_output = true;
                break;
            }
        }
    }
    assert!(
        saw_output,
        "session.output ephemeral event was not received"
    );

    // Ephemeral output must not appear in a fresh subscriber's replay ring.
    let latest_seq = conn.call_ok("state.snapshot", json!({}))["seq"]
        .as_u64()
        .expect("latest seq");
    assert!(latest_seq >= 1);
    let mut replay = runtime.connect("console-replay");
    replay.call_ok("events.subscribe", json!({"since": 0}));
    let mut replayed = Vec::new();
    for _ in 0..latest_seq {
        replayed.push(replay.read_event());
    }
    assert!(
        replayed.iter().all(|event| event.event != "session.output"),
        "session.output polluted the replay ring: {replayed:?}"
    );
    assert!(replayed.iter().all(|event| event.seq.is_some()));
    assert!(replayed
        .iter()
        .any(|event| event.event == "sessions.created"));

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn argv_uses_config_defaults_request_overrides_and_initial_prompt() {
    let env = SandboxEnv::new();
    write_config(
        &env,
        r#"
[general]
default_model = "cfg/model"
default_thinking = "medium"
default_preset = "planner"
"#,
    );
    let mut runtime = DaemonRuntime::start(env, vec!["--extra-flag".to_owned()]);
    let argv_file = runtime.env.root().join("argv.jsonl");
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("argv-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project_path,
            "name": "Default Session",
            "initial_prompt": "hello prompt",
        }),
    );
    let default_id = created["id"].as_str().expect("session id").to_owned();
    wait_for_banner(&mut conn, &default_id);
    let records = wait_for_argv_record(&argv_file, WAIT, 1);
    let record = last_record(&records);
    assert_eq!(arg_value(record, "--session-id"), Some(default_id.clone()));
    assert_eq!(arg_value(record, "--model").as_deref(), Some("cfg/model"));
    assert_eq!(arg_value(record, "--thinking").as_deref(), Some("medium"));
    assert_eq!(arg_value(record, "--preset").as_deref(), Some("planner"));
    assert_eq!(
        arg_value(record, "--name").as_deref(),
        Some("Default Session")
    );
    assert!(argv_contains_arg(record, "--extra-flag"));
    let args = record["argv"].as_array().expect("argv array");
    let dash_index = args
        .iter()
        .position(|value| value == "--")
        .expect("initial prompt separator `--`");
    assert_eq!(args.get(dash_index + 1), Some(&json!("hello prompt")));
    assert!(!args.iter().any(|value| value == "--mode"));
    assert_eq!(
        std::fs::canonicalize(record["cwd"].as_str().expect("cwd")).expect("canonical cwd"),
        std::fs::canonicalize(project.path()).expect("canonical project")
    );
    assert_eq!(record["term"], "xterm-256color");
    assert_eq!(record["colorterm"], "truecolor");

    let override_id = create_session(
        &mut conn,
        &project_path,
        json!({"model": "req/model", "thinking": "low", "preset": "coder"}),
    );
    wait_for_banner(&mut conn, &override_id);
    let records = wait_for_argv_record(&argv_file, WAIT, 2);
    let record = records
        .iter()
        .find(|record| arg_value(record, "--session-id") == Some(override_id.clone()))
        .expect("override argv record");
    assert_eq!(arg_value(record, "--model").as_deref(), Some("req/model"));
    assert_eq!(arg_value(record, "--thinking").as_deref(), Some("low"));
    assert_eq!(arg_value(record, "--preset").as_deref(), Some("coder"));
    assert!(arg_value(record, "--name").is_none());
    assert!(!argv_contains_arg(record, "--"));

    conn.call_ok(
        "sessions.close",
        json!({"session_id": default_id, "kill_process": true}),
    );
    conn.call_ok(
        "sessions.close",
        json!({"session_id": override_id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn input_echo_resize_errors_and_messages_compatibility() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("input-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();
    let id = create_session(&mut conn, &project_path, json!({}));
    wait_for_banner(&mut conn, &id);

    let input = encode_bytes(b"hello\r");
    assert_eq!(
        conn.call_ok("sessions.input", json!({"session_id": id, "data": input})),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &id, "echo:hello");

    assert_eq!(
        conn.call_ok(
            "sessions.prompt",
            json!({"session_id": id, "text": "second"})
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &id, "echo:second");
    assert_eq!(
        conn.call_ok(
            "sessions.steer",
            json!({"session_id": id, "text": "steered"})
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &id, "echo:steered");
    assert_eq!(
        conn.call_ok(
            "sessions.follow_up",
            json!({"session_id": id, "text": "followed"})
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &id, "echo:followed");

    let response = conn.call(
        "sessions.input",
        json!({"session_id": id, "data": "!!!not base64!!!"}),
    );
    assert_eq!(
        response.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest)
    );
    let response = conn.call(
        "sessions.resize",
        json!({"session_id": id, "cols": 999, "rows": 0}),
    );
    assert!(response.is_ok(), "resize failed: {:?}", response.error);
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["cols"], 500);
    assert_eq!(snapshot["rows"], 1);

    assert!(conn
        .call(
            "sessions.resize",
            json!({"session_id": id, "cols": 120, "rows": 40})
        )
        .is_ok());
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["cols"], 120);
    assert_eq!(snapshot["rows"], 40);

    let snapshot = conn.call_ok(
        "sessions.terminal",
        json!({"session_id": id, "cols": 90, "rows": 30}),
    );
    assert_eq!(snapshot["cols"], 90);
    assert_eq!(snapshot["rows"], 30);

    let messages = conn.call_ok("sessions.messages", json!({"session_id": id}));
    assert_eq!(messages, json!({"messages": []}));

    let unknown = conn.call("sessions.messages", json!({"session_id": "missing"}));
    assert_eq!(
        unknown.error.as_ref().map(|error| error.code),
        Some(ErrorCode::NotFound)
    );
    let unknown_terminal = conn.call("sessions.terminal", json!({"session_id": "missing"}));
    assert_eq!(
        unknown_terminal.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest)
    );
    for (method, params) in [
        (
            "sessions.input",
            json!({"session_id": "missing", "data": encode_bytes(b"x")}),
        ),
        (
            "sessions.resize",
            json!({"session_id": "missing", "cols": 80, "rows": 24}),
        ),
        (
            "sessions.prompt",
            json!({"session_id": "missing", "text": "hi"}),
        ),
        ("sessions.abort", json!({"session_id": "missing"})),
    ] {
        let response = conn.call(method, params);
        assert_eq!(
            response.error.as_ref().map(|error| error.code),
            Some(ErrorCode::InvalidRequest),
            "`{method}` should reject unknown/non-live session: {response:?}"
        );
    }

    let response = conn.call(
        "sessions.close",
        json!({"session_id": id, "kill_process": false}),
    );
    assert_eq!(
        response.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest),
        "live close with kill_process=false must be rejected"
    );
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["state"], "stopped");
    assert_eq!(snapshot["alive"], false);
    assert_eq!(
        decode_bytes(snapshot["data"].as_str().unwrap_or_default()).unwrap(),
        Vec::<u8>::new()
    );
    let messages = conn.call_ok("sessions.messages", json!({"session_id": id}));
    assert_eq!(messages, json!({"messages": []}));
    runtime.shutdown();
}

#[test]
fn session_exit_zero_becomes_stopped() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "0".to_owned()]);
    let mut conn = runtime.connect("exit-zero");
    let project = tempfile::tempdir().expect("project");
    let id = create_session(&mut conn, &project.path().to_string_lossy(), json!({}));
    let summary = wait_for_state(&mut conn, &id, "stopped");
    assert_eq!(summary["state"], "stopped");
    assert!(summary["last_error"].is_null());
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["alive"], false);
    assert_eq!(snapshot["state"], "stopped");
    runtime.shutdown();
}

#[test]
fn session_nonzero_exit_becomes_error_with_last_error() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "5".to_owned()]);
    let mut conn = runtime.connect("exit-five");
    let project = tempfile::tempdir().expect("project");
    let id = create_session(&mut conn, &project.path().to_string_lossy(), json!({}));
    let summary = wait_for_state(&mut conn, &id, "error");
    assert_eq!(summary["last_error"], "pi exited with code 5");
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": id}));
    assert_eq!(snapshot["alive"], false);
    assert_eq!(snapshot["state"], "error");
    runtime.shutdown();
}

#[test]
fn abort_and_close_kill_process_group_and_mark_stopped() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("kill-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let abort_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_banner(&mut conn, &abort_id);
    wait_until(WAIT, || !matching_processes(&abort_id).is_empty());
    let aborted = conn.call_ok("sessions.abort", json!({"session_id": abort_id}));
    assert_eq!(aborted["id"], abort_id.as_str());
    assert_eq!(aborted["state"], "stopped");
    wait_for_state(&mut conn, &abort_id, "stopped");
    assert!(
        wait_until(Duration::from_secs(3), || matching_processes(&abort_id)
            .is_empty()),
        "aborted console process for {abort_id} survived"
    );
    let snapshot = conn.call_ok("sessions.terminal", json!({"session_id": abort_id}));
    assert_eq!(snapshot["alive"], false);
    assert_eq!(snapshot["state"], "stopped");
    assert_eq!(
        decode_bytes(snapshot["data"].as_str().unwrap_or_default()).unwrap(),
        Vec::<u8>::new()
    );

    let close_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_banner(&mut conn, &close_id);
    wait_until(WAIT, || !matching_processes(&close_id).is_empty());
    assert_eq!(
        conn.call_ok(
            "sessions.close",
            json!({"session_id": close_id, "kill_process": true})
        ),
        json!({})
    );
    wait_for_state(&mut conn, &close_id, "stopped");
    assert!(
        wait_until(Duration::from_secs(3), || matching_processes(&close_id)
            .is_empty()),
        "closed console process for {close_id} survived"
    );
    runtime.shutdown();
}

#[test]
fn resume_respawns_with_same_session_id_and_stored_options() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let argv_file = runtime.env.root().join("argv.jsonl");
    let _argv_guard = EnvGuard::set("FAKE_CONSOLE_ARGV_FILE", &argv_file);
    let mut conn = runtime.connect("resume-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();
    let id = create_session(&mut conn, &project_path, json!({"name": "Resume Me"}));
    wait_for_banner(&mut conn, &id);
    let records = wait_for_argv_record(&argv_file, WAIT, 1);
    assert_eq!(
        arg_value(last_record(&records), "--session-id"),
        Some(id.clone())
    );

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");

    let resumed = conn.call_ok("sessions.resume", json!({"session_id": id}));
    assert_eq!(resumed["id"], id.as_str());
    assert_eq!(resumed["state"], "running");
    wait_for_banner(&mut conn, &id);
    let records = wait_for_argv_record(&argv_file, WAIT, 2);
    let record = last_record(&records);
    assert_eq!(arg_value(record, "--session-id"), Some(id.clone()));
    assert_eq!(arg_value(record, "--model").as_deref(), Some("fake/model"));
    assert_eq!(arg_value(record, "--thinking").as_deref(), Some("high"));
    assert_eq!(arg_value(record, "--name").as_deref(), Some("Resume Me"));

    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list");
    assert_eq!(
        rows.iter().filter(|row| row["id"] == id.as_str()).count(),
        1,
        "resume must not duplicate history rows"
    );
    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    runtime.shutdown();
}

#[test]
fn queued_session_starts_when_slot_frees_and_queued_prompt_is_rejected() {
    let env = SandboxEnv::new();
    write_config(
        &env,
        "[general]
max_concurrent_sessions = 1
",
    );
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("queue-client");
    let project = tempfile::tempdir().expect("project");
    let project_path = project.path().to_string_lossy().into_owned();

    let first = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &first, "running");
    let second = create_session(&mut conn, &project_path, json!({}));
    let second_summary = wait_for_state(&mut conn, &second, "queued");
    assert_eq!(second_summary["state"], "queued");

    let response = conn.call(
        "sessions.prompt",
        json!({"session_id": second, "text": "hi"}),
    );
    let error = response.error.as_ref().expect("queued prompt must fail");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("queued"),
        "unexpected queued error: {}",
        error.message
    );

    conn.call_ok("sessions.abort", json!({"session_id": first}));
    wait_for_state(&mut conn, &second, "running");
    wait_for_banner(&mut conn, &second);

    conn.call_ok("sessions.abort", json!({"session_id": second}));
    runtime.shutdown();
}

#[test]
fn set_model_thinking_rename_update_metadata_for_live_and_ended_sessions() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("metadata-client");
    let project = tempfile::tempdir().expect("project");
    let id = create_session(&mut conn, &project.path().to_string_lossy(), json!({}));
    wait_for_banner(&mut conn, &id);

    let updated = conn.call_ok(
        "sessions.set_model",
        json!({"session_id": id, "model": "newprovider/newmodel"}),
    );
    assert_eq!(updated["model"], "newprovider/newmodel");
    let updated = conn.call_ok(
        "sessions.set_thinking",
        json!({"session_id": id, "thinking": "low"}),
    );
    assert_eq!(updated["thinking"], "low");
    let updated = conn.call_ok(
        "sessions.rename",
        json!({"session_id": id, "name": "Renamed title"}),
    );
    assert_eq!(updated["title"], "Renamed title");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": id, "kill_process": true}),
    );
    wait_for_state(&mut conn, &id, "stopped");
    let updated = conn.call_ok(
        "sessions.set_model",
        json!({"session_id": id, "model": "ended/model"}),
    );
    assert_eq!(updated["model"], "ended/model");
    runtime.shutdown();
}
