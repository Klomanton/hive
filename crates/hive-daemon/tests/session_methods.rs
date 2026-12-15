use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, ErrorCode, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path, SandboxEnv};
use serde_json::{json, Value};

struct TestConn {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl TestConn {
    fn connect(socket_path: &Path) -> Self {
        let stream = UnixStream::connect(socket_path).expect("connect to daemon socket");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .expect("set write timeout");
        let writer = stream.try_clone().expect("clone socket");
        Self {
            writer,
            reader: BufReader::new(stream),
            next_id: 0,
        }
    }

    fn send_raw(&mut self, line: &str) {
        self.writer
            .write_all(line.as_bytes())
            .expect("write raw line");
        self.writer.flush().expect("flush raw line");
    }

    fn call(&mut self, method: &str, params: Value) -> Response {
        self.next_id += 1;
        let request = Request::new(format!("req-{}", self.next_id), method, params);
        let line = encode_line(&request).expect("encode request");
        self.send_raw(&line);
        self.read_response()
    }

    fn call_ok(&mut self, method: &str, params: Value) -> Value {
        let response = self.call(method, params);
        assert!(response.is_ok(), "`{method}` failed: {:?}", response.error);
        response.result.unwrap_or(Value::Null)
    }

    fn hello(&mut self) -> Value {
        self.call_ok(
            "hello",
            json!({
                "client": "hive-session-methods-test",
                "version": "0.1.0",
                "protocol": PROTOCOL_VERSION,
            }),
        )
    }

    fn read_response(&mut self) -> Response {
        loop {
            let mut line = String::new();
            let read = self
                .reader
                .read_line(&mut line)
                .expect("read response line");
            assert!(
                read > 0,
                "daemon closed the connection while a response was expected"
            );
            if line.trim().is_empty() {
                continue;
            }
            return decode_line(&line).expect("decode response");
        }
    }
}

fn start_daemon() -> (SandboxEnv, PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path("basic_run").to_string_lossy().into_owned(),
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

fn stop_daemon(mut conn: TestConn, handle: JoinHandle<Result<(), DaemonError>>) {
    let request = Request::new("shutdown-1", "daemon.shutdown", json!({}));
    let line = encode_line(&request).expect("encode shutdown");
    conn.send_raw(&line);

    // The daemon may close the connection before its async writer flushes the reply.
    let mut response_line = String::new();
    if let Ok(read) = conn.reader.read_line(&mut response_line) {
        if read > 0 {
            let response: Response = decode_line(&response_line).expect("decode shutdown response");
            assert!(
                response.is_ok(),
                "daemon.shutdown failed: {:?}",
                response.error
            );
        }
    }

    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn assert_error(response: &Response, expected: ErrorCode) {
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected error {expected}, got {response:?}"));
    assert_eq!(error.code, expected, "unexpected error: {error:?}");
}

#[test]
fn request_before_hello_is_rejected_and_hello_works() {
    let (_env, socket_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);

    let response = conn.call("projects.list", json!({}));
    assert_error(&response, ErrorCode::InvalidRequest);
    assert_eq!(response.id, "req-1");

    let hello = conn.hello();
    assert_eq!(hello["protocol"], PROTOCOL_VERSION);

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array(), "projects.list = {projects}");

    stop_daemon(conn, handle);
}

#[test]
fn projects_add_list_remove() {
    let (_env, socket_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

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

    stop_daemon(conn, handle);
}

#[test]
fn full_session_method_set_with_fake_pi() {
    let (_env, socket_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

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
    assert_eq!(created["state"], "idle");
    assert_eq!(created["pi_session_id"], "fake-session-id");

    let listed = conn.call_ok("sessions.list", json!({"project": project_path}));
    let items = listed.as_array().expect("sessions list array");
    assert!(
        items.iter().any(|item| item["id"] == session_id),
        "created session missing from project filter: {listed}"
    );
    let other = conn.call_ok("sessions.list", json!({"project": other_path}));
    assert_eq!(
        other.as_array().expect("sessions list array").len(),
        0,
        "project filter must exclude other projects: {other}"
    );

    let prompt = conn.call_ok(
        "sessions.prompt",
        json!({"session_id": session_id, "text": "Say hello"}),
    );
    assert_eq!(prompt, json!({}));

    let deadline = Instant::now() + Duration::from_secs(5);
    let state = loop {
        let snapshot = conn.call_ok("state.snapshot", json!({}));
        let sessions = snapshot["sessions"]
            .as_array()
            .expect("snapshot sessions array");
        let summary = sessions
            .iter()
            .find(|item| item["id"] == session_id)
            .expect("created session in snapshot");
        let state = summary["state"].as_str().unwrap_or_default().to_owned();
        if state == "done" {
            break state;
        }
        assert!(
            Instant::now() < deadline,
            "session did not reach done, last state {state}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(state, "done");

    let messages = conn.call_ok("sessions.messages", json!({"session_id": session_id}));
    assert!(
        messages["messages"].is_array(),
        "sessions.messages = {messages}"
    );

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
    assert_eq!(
        conn.call_ok(
            "sessions.follow_up",
            json!({"session_id": session_id, "text": "after that"}),
        ),
        json!({})
    );
    assert_eq!(
        conn.call_ok("sessions.abort", json!({"session_id": session_id})),
        json!({})
    );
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
    assert!(
        projects
            .iter()
            .any(|project| { project["path"] == project_path && project["valid"] == true }),
        "project missing from snapshot: {snapshot}"
    );
    let sessions = snapshot["sessions"]
        .as_array()
        .expect("snapshot sessions array");
    let summary = sessions
        .iter()
        .find(|item| item["id"] == session_id)
        .expect("session missing from snapshot");
    assert_eq!(summary["state"], "done");
    assert_eq!(summary["model"], "newprovider/newmodel");
    assert_eq!(summary["thinking"], "low");
    assert_eq!(summary["title"], "Renamed title");

    assert_eq!(conn.call_ok("notify.test", json!({})), json!({}));

    stop_daemon(conn, handle);
}

#[test]
fn unknown_method_keeps_connection_usable() {
    let (_env, socket_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let response = conn.call("sessions.future_method", json!({}));
    assert_error(&response, ErrorCode::UnknownMethod);

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array(), "projects.list = {projects}");

    stop_daemon(conn, handle);
}

#[test]
fn malformed_json_and_unimplemented_method_report_errors_and_keep_connection() {
    let (_env, socket_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);

    conn.send_raw("{not json\n");
    let response = conn.read_response();
    assert_eq!(response.id, "", "malformed line has no usable id");
    assert_error(&response, ErrorCode::InvalidRequest);

    conn.hello();

    let response = conn.call("modules.list", json!({}));
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected modules.list error, got {response:?}"));
    assert!(
        matches!(
            error.code,
            ErrorCode::NotImplemented | ErrorCode::InvalidRequest
        ),
        "modules.list must be recognized, got {error:?}"
    );
    assert_ne!(error.code, ErrorCode::UnknownMethod);
    assert_eq!(response.id, "req-2");

    let projects = conn.call_ok("projects.list", json!({}));
    assert!(projects.is_array(), "projects.list = {projects}");

    stop_daemon(conn, handle);
}
