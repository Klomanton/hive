//! Protocol and session method tests for the console daemon.

mod common;

use common::*;
use hive_ipc::{decode_line, encode_line, ErrorCode, Request, Response};
use hive_testkit::SandboxEnv;
use serde_json::{json, Value};

#[test]
fn request_before_hello_is_rejected_and_hello_works() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = TestConn::connect(&runtime.socket_path);

    let response = conn.call("projects.list", json!({}));
    let error = response.error.as_ref().expect("must require hello");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert_eq!(response.id, "req-1");

    let hello = conn.hello("session-methods-test");
    assert_eq!(hello["protocol"], hive_ipc::PROTOCOL_VERSION);

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array(), "projects.list = {projects}");
    runtime.shutdown();
}

#[test]
fn projects_add_list_remove() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("projects-test");

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let expected_name = project_dir
        .path()
        .file_name()
        .expect("tempdir file name")
        .to_string_lossy()
        .into_owned();

    let added = conn.call_ok("projects.add", json!({"path": project_path}));
    assert_eq!(added["path"], project_path);
    assert_eq!(added["name"], expected_name);
    assert_eq!(added["valid"], true);
    assert!(added["last_used"].is_null(), "added = {added}");
    assert!(added["added_at"].is_number(), "added = {added}");

    let listed = conn.call_ok("projects.list", json!({}));
    let items = listed.as_array().expect("projects list array");
    assert!(
        items.iter().any(|item| item["path"] == project_path),
        "added project missing from list: {listed}"
    );

    let removed = conn.call_ok("projects.remove", json!({"path": project_path}));
    assert_eq!(removed, json!({}));

    let listed = conn.call_ok("projects.list", json!({}));
    let items = listed.as_array().expect("projects list array");
    assert!(
        !items.iter().any(|item| item["path"] == project_path),
        "removed project still listed: {listed}"
    );
    runtime.shutdown();
}

#[test]
fn projects_remove_cascades_historical_sessions() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("projects-remove-history");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();

    conn.call_ok("projects.add", json!({"path": project_path}));
    let session_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &session_id, "running");
    conn.call_ok("sessions.abort", json!({"session_id": session_id}));
    wait_for_state(&mut conn, &session_id, "stopped");

    assert_eq!(
        conn.call_ok("projects.remove", json!({"path": project_path})),
        json!({})
    );
    let projects = conn.call_ok("projects.list", json!({}));
    assert!(
        !projects
            .as_array()
            .expect("projects.list array")
            .iter()
            .any(|project| project["path"] == project_path),
        "removed project still listed: {projects}"
    );
    let sessions = conn.call_ok("sessions.list", json!({"project": project_path}));
    assert_eq!(
        sessions,
        json!([]),
        "historical sessions of a removed project must be cascade-deleted"
    );
    runtime.shutdown();
}

#[test]
fn projects_remove_rejects_live_session_with_conflict() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("projects-remove-live");
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();

    conn.call_ok("projects.add", json!({"path": project_path}));
    let session_id = create_session(&mut conn, &project_path, json!({}));
    wait_for_state(&mut conn, &session_id, "running");

    let response = conn.call("projects.remove", json!({"path": project_path}));
    let error = response
        .error
        .as_ref()
        .expect("live project removal must fail");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(
        error.message.contains("project has active sessions"),
        "unexpected message: {}",
        error.message
    );

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(
        projects
            .as_array()
            .expect("projects.list array")
            .iter()
            .any(|project| project["path"] == project_path),
        "conflicting removal must keep the project: {projects}"
    );
    let sessions = conn.call_ok("sessions.list", json!({"project": project_path}));
    assert!(
        sessions
            .as_array()
            .expect("sessions.list array")
            .iter()
            .any(|session| session["id"] == session_id.as_str()),
        "conflicting removal must keep the live session: {sessions}"
    );
    conn.call_ok("sessions.abort", json!({"session_id": session_id}));
    runtime.shutdown();
}

#[test]
fn projects_remove_rejects_queued_session_with_conflict() {
    let env = SandboxEnv::new();
    write_config(&env, "[general]\nmax_concurrent_sessions = 1\n");
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("projects-remove-queued");
    let live_project = tempfile::tempdir().expect("live project tempdir");
    let live_path = live_project.path().to_string_lossy().into_owned();
    let queued_project = tempfile::tempdir().expect("queued project tempdir");
    let queued_path = queued_project.path().to_string_lossy().into_owned();

    let live_id = create_session(&mut conn, &live_path, json!({}));
    wait_for_state(&mut conn, &live_id, "running");
    conn.call_ok("projects.add", json!({"path": queued_path}));
    let queued_id = create_session(&mut conn, &queued_path, json!({}));
    wait_for_state(&mut conn, &queued_id, "queued");

    let response = conn.call("projects.remove", json!({"path": queued_path}));
    let error = response
        .error
        .as_ref()
        .expect("queued project removal must fail");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(
        error.message.contains("project has active sessions"),
        "unexpected message: {}",
        error.message
    );

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(
        projects
            .as_array()
            .expect("projects.list array")
            .iter()
            .any(|project| project["path"] == queued_path),
        "conflicting removal must keep the queued project: {projects}"
    );
    let sessions = conn.call_ok("sessions.list", json!({"project": queued_path}));
    assert!(
        sessions
            .as_array()
            .expect("sessions.list array")
            .iter()
            .any(|session| session["id"] == queued_id.as_str() && session["state"] == "queued"),
        "conflicting removal must keep the queued session: {sessions}"
    );
    conn.call_ok(
        "sessions.close",
        json!({"session_id": queued_id, "kill_process": false}),
    );
    conn.call_ok("sessions.abort", json!({"session_id": live_id}));
    runtime.shutdown();
}

#[test]
fn full_session_method_set_with_fake_console() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("session-methods-full");

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let other_project = tempfile::tempdir().expect("other project tempdir");
    let other_path = other_project.path().to_string_lossy().into_owned();

    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project_path,
            "model": "fake/model",
            "thinking": "high",
            "name": "Initial title",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();
    assert_eq!(created["project_path"], project_path);
    assert_eq!(created["model"], "fake/model");
    assert_eq!(created["thinking"], "high");
    assert_eq!(created["title"], "Initial title");
    assert_eq!(created["state"], "running");
    assert_eq!(created["pi_session_id"], session_id.as_str());
    assert!(created["pi_session_file"].is_null());
    wait_for_banner(&mut conn, &session_id);

    let listed = conn.call_ok("sessions.list", json!({"project": project_path}));
    let items = listed.as_array().expect("sessions list array");
    assert!(items.iter().any(|item| item["id"] == session_id));
    let other = conn.call_ok("sessions.list", json!({"project": other_path}));
    assert_eq!(other.as_array().expect("sessions list array").len(), 0);

    assert_eq!(
        conn.call_ok(
            "sessions.prompt",
            json!({"session_id": session_id, "text": "Say hello"}),
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &session_id, "echo:Say hello");

    let messages = conn.call_ok("sessions.messages", json!({"session_id": session_id}));
    assert_eq!(messages, json!({"messages": []}));

    let updated = conn.call_ok(
        "sessions.set_model",
        json!({"session_id": session_id, "model": "newprovider/newmodel"}),
    );
    assert_eq!(updated["model"], "newprovider/newmodel");

    let updated = conn.call_ok(
        "sessions.set_thinking",
        json!({"session_id": session_id, "thinking": "low"}),
    );
    assert_eq!(updated["thinking"], "low");

    let updated = conn.call_ok(
        "sessions.rename",
        json!({"session_id": session_id, "name": "Renamed title"}),
    );
    assert_eq!(updated["title"], "Renamed title");

    assert_eq!(
        conn.call_ok(
            "sessions.steer",
            json!({"session_id": session_id, "text": "steer now"}),
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &session_id, "echo:steer now");
    assert_eq!(
        conn.call_ok(
            "sessions.follow_up",
            json!({"session_id": session_id, "text": "after that"}),
        ),
        json!({})
    );
    wait_for_terminal_output(&mut conn, &session_id, "echo:after that");

    let aborted = conn.call_ok("sessions.abort", json!({"session_id": session_id}));
    assert_eq!(aborted["state"], "stopped");
    wait_for_state(&mut conn, &session_id, "stopped");
    assert_eq!(
        conn.call_ok(
            "sessions.close",
            json!({"session_id": session_id, "kill_process": false}),
        ),
        json!({})
    );

    let snapshot = conn.call_ok("state.snapshot", json!({}));
    let projects = snapshot["projects"]
        .as_array()
        .expect("snapshot projects array");
    assert!(projects
        .iter()
        .any(|project| project["path"] == project_path && project["valid"] == true));
    let sessions = snapshot["sessions"]
        .as_array()
        .expect("snapshot sessions array");
    let summary = sessions
        .iter()
        .find(|item| item["id"] == session_id)
        .expect("session missing from snapshot");
    assert_eq!(summary["state"], "stopped");
    assert_eq!(summary["model"], "newprovider/newmodel");
    assert_eq!(summary["thinking"], "low");
    assert_eq!(summary["title"], "Renamed title");

    assert_eq!(conn.call_ok("notify.test", json!({})), json!({}));
    runtime.shutdown();
}

#[test]
fn unknown_method_keeps_connection_usable() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("unknown-method");

    let response = conn.call("sessions.future_method", json!({}));
    let error = response.error.as_ref().expect("unknown method error");
    assert_eq!(error.code, ErrorCode::UnknownMethod);

    let response = conn.call(
        "sessions.ui_response",
        json!({"session_id": "x", "request_id": "y", "answer": "z"}),
    );
    assert_eq!(
        response.error.as_ref().map(|error| error.code),
        Some(ErrorCode::UnknownMethod),
        "dialog ui_response method must be gone"
    );

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array());
    runtime.shutdown();
}

#[test]
fn malformed_json_and_unimplemented_method_report_errors_and_keep_connection() {
    let env = SandboxEnv::new();
    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = TestConn::connect(&runtime.socket_path);

    conn.send_raw("{not json\n");
    let response = conn.read_response();
    assert_eq!(response.id, "", "malformed line has no usable id");
    assert_eq!(
        response.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest)
    );

    conn.hello("malformed-test");

    let response = conn.call("modules.act", json!({}));
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected modules.act error, got {response:?}"));
    assert!(
        matches!(
            error.code,
            ErrorCode::NotImplemented | ErrorCode::InvalidRequest
        ),
        "modules.act must be recognized, got {error:?}"
    );
    assert_ne!(error.code, ErrorCode::UnknownMethod);
    assert_eq!(response.id, "req-2");

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array());

    // Raw wire helpers still decode server responses.
    let request = Request::new("wire-1", "projects.list", json!({}));
    let line = encode_line(&request).expect("encode");
    let decoded: Request = decode_line(&line).expect("decode");
    assert_eq!(decoded, request);
    let _: Response = decode_line(&encode_line(&Response::ok_empty("x")).unwrap()).unwrap();
    let _: Value = projects;
    runtime.shutdown();
}
