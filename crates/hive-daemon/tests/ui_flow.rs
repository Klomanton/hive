use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Event as IpcEvent, Request, Response, PROTOCOL_VERSION};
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
                "client": "hive-ui-flow-test",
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

    fn read_event(&mut self) -> IpcEvent {
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).expect("read event line");
            assert!(read > 0, "daemon closed the subscription connection");
            if line.trim().is_empty() {
                continue;
            }
            return decode_line(&line).expect("decode event");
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

fn session_state_is(event: &IpcEvent, session_id: &str, state: &str) -> bool {
    event.event == "session.state"
        && event.data["session_id"] == session_id
        && event.data["state"] == state
}

fn run_ui_flow(scenario: &str, request_id: &str, method: &str, answer: Value) {
    let (_env, socket_path, handle) = start_daemon(scenario);

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let created = control.call_ok(
        "sessions.create",
        json!({
            "project": project_path,
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Go",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_waiting = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "no session.ui_request for {session_id}"
        );
        let event = events.read_event();
        if session_state_is(&event, &session_id, "waiting_user") {
            saw_waiting = true;
        }
        if event.event == "session.ui_request" && event.data["session_id"] == session_id.as_str() {
            assert_eq!(event.data["request"]["id"], request_id);
            assert_eq!(event.data["request"]["method"], method);
            break;
        }
    }
    assert!(saw_waiting, "session never entered waiting_user");

    let answered = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": request_id,
            "answer": answer,
        }),
    );
    assert!(
        answered.is_ok(),
        "sessions.ui_response failed: {:?}",
        answered.error
    );

    let mut saw_running = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "session did not reach done after ui_response"
        );
        let event = events.read_event();
        if session_state_is(&event, &session_id, "running") {
            saw_running = true;
        }
        if session_state_is(&event, &session_id, "done") {
            break;
        }
    }
    assert!(
        saw_running,
        "session did not return to running after the answer"
    );

    let listed = control.call_ok("sessions.list", json!({"project": project_path}));
    let sessions = listed.as_array().expect("sessions list array");
    let summary = sessions
        .iter()
        .find(|item| item["id"] == session_id)
        .expect("created session in sessions.list");
    assert_eq!(summary["state"], "done");

    drop(events);
    stop_daemon(control, handle);
}

/// UC-4 / spec §5.4: a confirm request makes the session `waiting_user`, the UI answer returns
/// it to `running` and the run finishes `done` (T12).
#[test]
fn confirm_ui_request_waits_for_answer_and_finishes_done() {
    run_ui_flow("ask_user", "ui-1", "confirm", json!({"confirmed": false}));
}

/// UC-4 / spec §5.4: a select request is answered with the chosen option value (T12).
#[test]
fn select_ui_request_accepts_value_answer() {
    run_ui_flow(
        "ask_user_select",
        "ui-sel-1",
        "select",
        json!({"value": "Alpha"}),
    );
}
