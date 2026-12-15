use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, ErrorCode, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path, SandboxEnv, Scenario};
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
                "client": "hive-resume-flow-test",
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

fn start_daemon(scenario: &str) -> (SandboxEnv, PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path(scenario).to_string_lossy().into_owned(),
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

fn wait_for_state(conn: &mut TestConn, session_id: &str, expected: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snapshot = conn.call_ok("state.snapshot", json!({}));
        let sessions = snapshot["sessions"]
            .as_array()
            .expect("snapshot sessions array");
        let summary = sessions
            .iter()
            .find(|item| item["id"] == session_id)
            .expect("session in snapshot");
        let state = summary["state"].as_str().unwrap_or_default().to_owned();
        if state == expected {
            return summary.clone();
        }
        assert!(
            Instant::now() < deadline,
            "session did not reach {expected}, last state {state}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Spec §3 UC-7, §5.1, §6.1 / T11: close a session, resume it from history without duplicating
/// the history row and reload its messages from pi.
#[test]
fn close_then_resume_preserves_history_and_messages() {
    let (_env, socket_path, handle) = start_daemon("session_history");
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project_path,
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Hello",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();
    wait_for_state(&mut conn, &session_id, "done");

    let scenario = Scenario::load(scenario_path("session_history")).expect("load scenario");
    let expected_messages = Value::Array(scenario.messages);
    let messages = conn.call_ok("sessions.messages", json!({"session_id": session_id}));
    let loaded = messages["messages"]
        .as_array()
        .expect("messages array in sessions.messages");
    assert_eq!(loaded.len(), 2);
    assert_eq!(Value::Array(loaded.clone()), expected_messages);

    assert_eq!(
        conn.call_ok(
            "sessions.close",
            json!({"session_id": session_id, "kill_process": false}),
        ),
        json!({})
    );

    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list array");
    assert_eq!(rows.len(), 1, "closed session row must be kept: {listed}");
    assert_eq!(rows[0]["id"], session_id);
    assert_eq!(rows[0]["state"], "done");

    let resumed = conn.call_ok("sessions.resume", json!({"session_id": session_id}));
    assert_eq!(resumed["id"], session_id);
    wait_for_state(&mut conn, &session_id, "idle");

    let listed = conn.call_ok("sessions.list", json!({}));
    let rows = listed.as_array().expect("sessions list array");
    assert_eq!(rows.len(), 1, "resume must not duplicate history: {listed}");
    assert_eq!(rows[0]["id"], session_id);

    let messages = conn.call_ok("sessions.messages", json!({"session_id": session_id}));
    let loaded = messages["messages"]
        .as_array()
        .expect("messages array in sessions.messages");
    assert_eq!(loaded.len(), 2);
    assert_eq!(Value::Array(loaded.clone()), expected_messages);

    stop_daemon(conn, handle);
}

/// Spec §6.1 / T11: resuming an unknown session id returns a `not_found` error.
#[test]
fn resume_unknown_session_is_not_found() {
    let (_env, socket_path, handle) = start_daemon("session_history");
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let response = conn.call("sessions.resume", json!({"session_id": "missing-session"}));
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected not_found error, got {response:?}"));
    assert_eq!(
        error.code,
        ErrorCode::NotFound,
        "unexpected error: {error:?}"
    );

    stop_daemon(conn, handle);
}
