use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{
    decode_line, encode_line, ErrorCode, Event as IpcEvent, Request, Response, PROTOCOL_VERSION,
};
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
                "client": "hive-ui-bridge-flow-test",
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

fn start_daemon(
    scenario: &str,
    config_toml: Option<&str>,
) -> (SandboxEnv, PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let env = SandboxEnv::new();
    if let Some(text) = config_toml {
        std::fs::write(env.config_dir().join("config.toml"), text).expect("write config");
    }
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

fn create_session(control: &mut TestConn, project_path: &str) -> String {
    let created = control.call_ok(
        "sessions.create",
        json!({
            "project": project_path,
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Go",
        }),
    );
    created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned()
}

fn session_summary(control: &mut TestConn, project_path: &str, session_id: &str) -> Value {
    let listed = control.call_ok("sessions.list", json!({"project": project_path}));
    listed
        .as_array()
        .expect("sessions list array")
        .iter()
        .find(|item| item["id"] == session_id)
        .cloned()
        .unwrap_or_else(|| panic!("session {session_id} missing from sessions.list: {listed}"))
}

/// Spec §5.4: a blocking request with a timeout is expired by the daemon, answered `cancelled`
/// to pi and returns the session from `waiting_user` to `running` before finishing `done` (T12).
#[test]
fn timed_out_dialog_is_cancelled_and_session_finishes_done() {
    let (env, socket_path, handle) = start_daemon("ask_user_timeout", None);

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let session_id = create_session(&mut control, &project_path);

    let deadline = Instant::now() + Duration::from_secs(3);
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
            assert_eq!(event.data["request"]["id"], "ui-timeout-1");
            assert_eq!(event.data["request"]["method"], "confirm");
            break;
        }
    }
    assert!(saw_waiting, "session never entered waiting_user");

    let mut saw_running = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out dialog did not lead to done"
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
        "session did not return to running after the dialog expired"
    );
    assert_eq!(
        session_summary(&mut control, &project_path, &session_id)["state"],
        "done"
    );

    // The request is gone from the queue once expired: a late answer is rejected readably.
    let late = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-timeout-1",
            "answer": {"confirmed": true},
        }),
    );
    let error = late.error.expect("late answer must be rejected");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("ui-timeout-1") && error.message.contains("not pending"),
        "unexpected error: {error}"
    );

    // Request content is never logged at info level.
    let log = std::fs::read_to_string(env.data_dir().join("logs").join("hived.log"))
        .expect("read daemon log");
    assert!(log.contains("extension_ui_request id=ui-timeout-1 method=confirm"));
    assert!(!log.contains("Clear session?"));
    assert!(!log.contains("All messages will be lost."));

    drop(events);
    stop_daemon(control, handle);
}

/// Spec §5.4: with the default `ask` policy a fire-and-forget `notify` is published to the UI
/// but never queued and never moves the session to `waiting_user` (T12).
#[test]
fn notify_with_ask_policy_is_published_without_waiting_user() {
    let (_env, socket_path, handle) = start_daemon("ui_notify", None);

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let session_id = create_session(&mut control, &project_path);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_notify = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "session {session_id} did not finish"
        );
        let event = events.read_event();
        let for_session = event.data["session_id"] == session_id.as_str();
        if for_session && session_state_is(&event, &session_id, "waiting_user") {
            panic!("notify must not move the session to waiting_user: {event:?}");
        }
        if event.event == "session.ui_request" && for_session {
            assert_eq!(event.data["request"]["id"], "ui-notify-1");
            assert_eq!(event.data["request"]["method"], "notify");
            saw_notify = true;
        }
        if session_state_is(&event, &session_id, "done") {
            break;
        }
    }
    assert!(saw_notify, "notify request was not published to the UI");
    assert_eq!(
        session_summary(&mut control, &project_path, &session_id)["state"],
        "done"
    );

    drop(events);
    stop_daemon(control, handle);
}

/// Spec §5.4: under `ui_policy = auto-trust-safe` a trusted `notify` is auto-acknowledged with
/// no `session.ui_request` event and the run finishes `done` (T12).
#[test]
fn notify_with_auto_trust_safe_is_not_published() {
    let (_env, socket_path, handle) = start_daemon(
        "ui_notify",
        Some("[general]\nui_policy = \"auto-trust-safe\"\n"),
    );

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let session_id = create_session(&mut control, &project_path);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(
            Instant::now() < deadline,
            "session {session_id} did not finish"
        );
        let event = events.read_event();
        let for_session = event.data["session_id"] == session_id.as_str();
        if for_session && event.event == "session.ui_request" {
            panic!("auto-trust-safe must not publish trusted UI request: {event:?}");
        }
        if session_state_is(&event, &session_id, "waiting_user") {
            panic!("auto-trust-safe notify must not wait for user: {event:?}");
        }
        if session_state_is(&event, &session_id, "done") {
            break;
        }
    }
    assert_eq!(
        session_summary(&mut control, &project_path, &session_id)["state"],
        "done"
    );

    drop(events);
    stop_daemon(control, handle);
}

/// Spec §5.4: queued dialogs are answered one by one; the session stays `waiting_user` until the
/// last queued request is answered, then returns to `running` and finishes `done` (T12).
#[test]
fn answering_one_of_two_queued_dialogs_stays_waiting_user() {
    let (_env, socket_path, handle) = start_daemon("ui_two_requests", None);

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let session_id = create_session(&mut control, &project_path);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen_ids = Vec::new();
    let mut saw_waiting = false;
    while seen_ids.len() < 2 {
        assert!(
            Instant::now() < deadline,
            "only saw UI requests {seen_ids:?} for {session_id}"
        );
        let event = events.read_event();
        if session_state_is(&event, &session_id, "waiting_user") {
            saw_waiting = true;
        }
        if event.event == "session.ui_request" && event.data["session_id"] == session_id.as_str() {
            let id = event.data["request"]["id"]
                .as_str()
                .expect("request id")
                .to_owned();
            seen_ids.push(id);
        }
    }
    assert!(saw_waiting, "session never entered waiting_user");
    assert_eq!(seen_ids, ["ui-a", "ui-b"]);

    // An unknown id is rejected with a readable invalid_request error.
    let unknown = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-missing",
            "answer": {"confirmed": true},
        }),
    );
    assert_eq!(
        unknown.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest)
    );

    let first = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-a",
            "answer": {"confirmed": false},
        }),
    );
    assert!(first.is_ok(), "first answer failed: {:?}", first.error);
    assert_eq!(
        session_summary(&mut control, &project_path, &session_id)["state"],
        "waiting_user",
        "session must stay waiting_user while the second dialog is queued"
    );

    // Answering the same request again is rejected as already answered.
    let duplicate = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-a",
            "answer": {"confirmed": false},
        }),
    );
    assert_eq!(
        duplicate.error.as_ref().map(|error| error.code),
        Some(ErrorCode::InvalidRequest)
    );

    let second = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-b",
            "answer": {"confirmed": true},
        }),
    );
    assert!(second.is_ok(), "second answer failed: {:?}", second.error);

    let mut saw_running = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "session did not reach done after the last dialog was answered"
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
        "session did not return to running after the last answer"
    );

    drop(events);
    stop_daemon(control, handle);
}

/// Spec §5.4: a malformed `answer` is rejected without removing or cancelling the dialog.
#[test]
fn malformed_ui_answer_is_rejected_without_cancelling_dialog() {
    let (_env, socket_path, handle) = start_daemon("ask_user", None);

    let mut events = TestConn::connect(&socket_path);
    events.hello();
    events.call_ok("events.subscribe", json!({}));

    let mut control = TestConn::connect(&socket_path);
    control.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let project_path = project_dir.path().to_string_lossy().into_owned();
    let session_id = create_session(&mut control, &project_path);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(
            Instant::now() < deadline,
            "no session.ui_request for {session_id}"
        );
        let event = events.read_event();
        if event.event == "session.ui_request" && event.data["session_id"] == session_id.as_str() {
            assert_eq!(event.data["request"]["id"], "ui-1");
            break;
        }
    }

    let malformed = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-1",
            "answer": 42,
        }),
    );
    let error = malformed.error.expect("malformed answer must be rejected");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("answer"),
        "unexpected error: {error}"
    );
    assert_eq!(
        session_summary(&mut control, &project_path, &session_id)["state"],
        "waiting_user",
        "malformed answer must not cancel the pending dialog"
    );

    let answered = control.call(
        "sessions.ui_response",
        json!({
            "session_id": session_id,
            "request_id": "ui-1",
            "answer": {"confirmed": true},
        }),
    );
    assert!(
        answered.is_ok(),
        "valid answer failed: {:?}",
        answered.error
    );

    loop {
        assert!(
            Instant::now() < deadline,
            "session did not reach done after valid answer"
        );
        let event = events.read_event();
        if session_state_is(&event, &session_id, "done") {
            break;
        }
    }

    drop(events);
    stop_daemon(control, handle);
}
