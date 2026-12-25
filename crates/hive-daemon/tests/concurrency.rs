use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::{DaemonError, DaemonOptions};
use hive_ipc::{decode_line, encode_line, HelloParams, Request, Response, PROTOCOL_VERSION};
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
                "client": "hive-concurrency-test",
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

    fn read_event(&mut self) -> hive_ipc::Event {
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).expect("read event line");
            assert!(read > 0, "daemon closed the event stream");
            if line.trim().is_empty() {
                continue;
            }
            return decode_line(&line).expect("decode event");
        }
    }
}

struct DaemonRuntime {
    socket_path: PathBuf,
    handle: Option<JoinHandle<Result<(), DaemonError>>>,
}

impl DaemonRuntime {
    fn start(env: &SandboxEnv) -> Self {
        let socket_path = env.socket_file();
        let options = DaemonOptions {
            socket_path: Some(socket_path.clone()),
            db_path: Some(env.db_file()),
            pi_bin: Some(binary_path().expect("fake-pi binary")),
            pi_extra_args: vec![
                "--scenario".to_owned(),
                scenario_path("slow_stream").to_string_lossy().into_owned(),
            ],
        };
        let handle = std::thread::spawn(move || hive_daemon::run(options));
        let runtime = Self {
            socket_path,
            handle: Some(handle),
        };

        let deadline = Instant::now() + Duration::from_secs(5);
        while !runtime.socket_path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            runtime.socket_path.exists(),
            "hived did not create {}",
            runtime.socket_path.display()
        );
        runtime
    }

    fn shutdown(mut self) {
        self.stop(true);
    }

    fn stop(&mut self, assert_ok: bool) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        request_shutdown(&self.socket_path);
        let result = handle.join();
        if assert_ok {
            let result = result.expect("daemon thread panicked");
            assert!(result.is_ok(), "daemon exited with error: {result:?}");
        }
    }
}

impl Drop for DaemonRuntime {
    fn drop(&mut self) {
        if self.handle.is_some() {
            self.stop(false);
        }
    }
}

/// Sends `daemon.shutdown` over a fresh connection; best effort, used by both the happy path and
/// the drop guard so the daemon is always stopped and joined.
fn request_shutdown(socket_path: &Path) {
    let Ok(stream) = UnixStream::connect(socket_path) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);

    let hello = Request::hello(
        "guard-hello",
        HelloParams {
            client: "hive-concurrency-test".to_owned(),
            version: "0.1.0".to_owned(),
            protocol: PROTOCOL_VERSION,
        },
    );
    send_request(&mut writer, &hello);
    let mut line = String::new();
    let _ = reader.read_line(&mut line);

    let shutdown = Request::new("guard-shutdown", "daemon.shutdown", json!({}));
    send_request(&mut writer, &shutdown);
    line.clear();
    let _ = reader.read_line(&mut line);
}

fn send_request(writer: &mut UnixStream, request: &Request) {
    if let Ok(line) = encode_line(request) {
        let _ = writer.write_all(line.as_bytes());
        let _ = writer.flush();
    }
}

fn occupies_slot(state: &str) -> bool {
    matches!(
        state,
        "starting" | "idle" | "running" | "waiting_user" | "compacting"
    )
}

fn session_state(session: &Value) -> &str {
    session["state"].as_str().unwrap_or_default()
}

/// Spec §3 UC-3, §7 `queued`, §10, §13 / plan T20: with `max_concurrent_sessions = 2`, creating
/// three sessions starts at most two and queues the third; the queued session starts after a slot
/// frees and no more than two sessions ever occupy a slot simultaneously.
#[test]
fn concurrency_limit_queues_extra_sessions_and_starts_them_after_slot_frees() {
    let env = SandboxEnv::new();
    let config_dir = env.config_dir();
    let project_dir = env.root().join("project");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::create_dir_all(&project_dir).expect("create project dir");
    fs::write(
        config_dir.join("config.toml"),
        "[general]\nmax_concurrent_sessions = 2\n",
    )
    .expect("write config");

    let runtime = DaemonRuntime::start(&env);
    let socket_path = runtime.socket_path.clone();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let project = project_dir.to_string_lossy().into_owned();
    let mut ids = Vec::new();
    for _ in 0..3 {
        let created = conn.call_ok(
            "sessions.create",
            json!({
                "project": project,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "stream slowly",
            }),
        );
        let id = created["id"]
            .as_str()
            .unwrap_or_else(|| panic!("session id missing from create response: {created}"))
            .to_owned();
        ids.push(id);
    }

    let listed = conn.call_ok("sessions.list", json!({}));
    let sessions = listed
        .as_array()
        .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"));
    assert_eq!(sessions.len(), 3, "all three sessions listed: {listed}");

    let running = sessions
        .iter()
        .filter(|session| session_state(session) == "running")
        .count();
    assert!(
        running <= 2,
        "at most max_concurrent_sessions=2 sessions may run: {listed}"
    );
    let active_slots = sessions
        .iter()
        .filter(|session| occupies_slot(session_state(session)))
        .count();
    assert_eq!(
        active_slots, 2,
        "exactly two sessions hold slots with limit 2: {listed}"
    );
    let queued: Vec<&Value> = sessions
        .iter()
        .filter(|session| session_state(session) == "queued")
        .collect();
    assert_eq!(
        queued.len(),
        1,
        "the third session must be queued: {listed}"
    );
    let queued_id = queued[0]["id"]
        .as_str()
        .expect("queued session id")
        .to_owned();
    assert!(ids.contains(&queued_id), "queued session is one of ours");

    let snapshot = conn.call_ok("state.snapshot", json!({}));
    let counts = snapshot
        .get("counts")
        .unwrap_or_else(|| panic!("state.snapshot must include counts: {snapshot}"));
    assert_eq!(
        counts["queued"], 1,
        "state.snapshot counts must include queued sessions: {snapshot}"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut queued_started = false;
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let sessions = listed
            .as_array()
            .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"));
        let active_slots = sessions
            .iter()
            .filter(|session| occupies_slot(session_state(session)))
            .count();
        assert!(
            active_slots <= 2,
            "concurrency limit exceeded while polling: {listed}"
        );
        if let Some(session) = sessions.iter().find(|session| session["id"] == queued_id) {
            if session_state(session) != "queued" {
                queued_started = true;
            }
        }
        let done = sessions
            .iter()
            .filter(|session| session_state(session) == "done")
            .count();
        if done == 3 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sessions did not finish before the deadline: {listed}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        queued_started,
        "the queued session must transition to running/done after a slot frees"
    );

    // Replay the retained events and verify the limit was never exceeded at any transition.
    let mut subscriber = TestConn::connect(&socket_path);
    subscriber.hello();
    subscriber.call_ok("events.subscribe", json!({}));
    let mut states: HashMap<String, String> = HashMap::new();
    let mut max_slots = 0usize;
    let mut saw_all_done = false;
    for _ in 0..2000 {
        let event = subscriber.read_event();
        if event.event != "session.state" {
            continue;
        }
        let session_id = event.data["session_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let state = event.data["state"].as_str().unwrap_or_default().to_owned();
        states.insert(session_id, state);
        let active_slots = states.values().filter(|state| occupies_slot(state)).count();
        max_slots = max_slots.max(active_slots);
        if ids
            .iter()
            .all(|id| states.get(id).map(String::as_str) == Some("done"))
        {
            saw_all_done = true;
            break;
        }
    }
    assert!(
        saw_all_done,
        "event replay did not reach done for all sessions"
    );
    assert!(
        max_slots <= 2,
        "event stream observed {max_slots} sessions holding slots simultaneously"
    );
    drop(subscriber);

    runtime.shutdown();
}

fn single_slot_config(env: &SandboxEnv) -> (String, String) {
    let config_dir = env.config_dir();
    let project_dir = env.root().join("project");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::create_dir_all(&project_dir).expect("create project dir");
    let status_file = env.state_dir().join("status.json");
    fs::write(
        config_dir.join("config.toml"),
        format!(
            "[general]\nmax_concurrent_sessions = 1\n[bar]\nstatus_file = \"{}\"\n",
            status_file.display()
        ),
    )
    .expect("write config");
    (
        project_dir.to_string_lossy().into_owned(),
        status_file.to_string_lossy().into_owned(),
    )
}

fn wait_for_state(conn: &mut TestConn, id: &str, expected: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let sessions = listed
            .as_array()
            .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"));
        if sessions
            .iter()
            .find(|session| session["id"] == id)
            .is_some_and(|session| session_state(session) == expected)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not reach `{expected}`: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn create_session(conn: &mut TestConn, project: &str, prompt: Option<&str>) -> (String, Value) {
    let mut params = json!({
        "project": project,
        "model": "fake/model",
        "thinking": "high",
    });
    if let Some(prompt) = prompt {
        params["initial_prompt"] = json!(prompt);
    }
    let created = conn.call_ok("sessions.create", params);
    let id = created["id"]
        .as_str()
        .unwrap_or_else(|| panic!("session id missing from create response: {created}"))
        .to_owned();
    (id, created)
}

/// M5/T20 review finding: aborting the slot-holding session must release the slot and start the
/// queued session instead of stalling the queue forever.
#[test]
fn aborting_running_session_releases_slot_and_starts_queued() {
    let env = SandboxEnv::new();
    let (project, _status_file) = single_slot_config(&env);
    let runtime = DaemonRuntime::start(&env);
    let mut conn = TestConn::connect(&runtime.socket_path);
    conn.hello();

    let (first_id, first) = create_session(&mut conn, &project, Some("stream slowly"));
    assert_eq!(session_state(&first), "running");
    let (second_id, second) = create_session(&mut conn, &project, Some("stream slowly"));
    assert_eq!(
        session_state(&second),
        "queued",
        "second session must queue with limit 1"
    );

    assert_eq!(
        conn.call_ok("sessions.abort", json!({"session_id": first_id})),
        json!({})
    );

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let sessions = listed.as_array().expect("sessions list array");
        let state = sessions
            .iter()
            .find(|session| session["id"] == second_id)
            .map(session_state)
            .unwrap_or_default();
        if state != "queued" {
            assert!(
                matches!(state, "starting" | "idle" | "running" | "done"),
                "queued session did not start after abort: {listed}"
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "queued session was not started after abort: {listed}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    runtime.shutdown();
}

/// M5/T20 review finding: re-prompting an idle/done session must reserve a slot through the
/// scheduler and fail cleanly without changing state or queueing when the limit is full.
#[test]
fn prompt_on_inactive_session_is_rejected_when_limit_is_full() {
    let env = SandboxEnv::new();
    let (project, _status_file) = single_slot_config(&env);
    let runtime = DaemonRuntime::start(&env);
    let socket_path = runtime.socket_path.clone();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let (first_id, _) = create_session(&mut conn, &project, Some("stream slowly"));
    wait_for_state(&mut conn, &first_id, "done");

    let (second_id, second) = create_session(&mut conn, &project, Some("stream slowly"));
    assert_eq!(session_state(&second), "running");

    let response = conn.call(
        "sessions.prompt",
        json!({"session_id": first_id, "text": "prompt while full"}),
    );
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected concurrency error, got {response:?}"));
    assert_eq!(error.code, hive_ipc::ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("concurrency limit"),
        "unexpected error message: {}",
        error.message
    );
    wait_for_state(&mut conn, &first_id, "done");

    conn.call_ok("sessions.abort", json!({"session_id": second_id}));
    conn.call_ok(
        "sessions.prompt",
        json!({"session_id": first_id, "text": "prompt after slot frees"}),
    );

    runtime.shutdown();
}

/// M5/T20 review finding: resuming a stored session must also respect the concurrency limit,
/// leave the stored state unchanged on rejection, and proceed once a slot frees.
#[test]
fn resume_is_rejected_when_limit_is_full_and_succeeds_after_slot_frees() {
    let env = SandboxEnv::new();
    let (project, _status_file) = single_slot_config(&env);
    let runtime = DaemonRuntime::start(&env);
    let mut conn = TestConn::connect(&runtime.socket_path);
    conn.hello();

    let (first_id, _) = create_session(&mut conn, &project, Some("stream slowly"));
    wait_for_state(&mut conn, &first_id, "done");
    conn.call_ok(
        "sessions.close",
        json!({"session_id": first_id, "kill_process": false}),
    );

    let (second_id, second) = create_session(&mut conn, &project, Some("stream slowly"));
    assert_eq!(session_state(&second), "running");

    let response = conn.call("sessions.resume", json!({"session_id": first_id}));
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("expected concurrency error, got {response:?}"));
    assert_eq!(error.code, hive_ipc::ErrorCode::InvalidRequest);
    assert!(
        error.message.contains("concurrency limit"),
        "unexpected error message: {}",
        error.message
    );
    wait_for_state(&mut conn, &first_id, "done");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": second_id, "kill_process": false}),
    );
    let resumed = conn.call_ok("sessions.resume", json!({"session_id": first_id}));
    assert_eq!(resumed["id"], first_id);

    runtime.shutdown();
}

/// M5/T20 review finding: closing a queued session records it as stopped in the ended-session
/// snapshot (bar status) and it must never spawn later when a slot frees.
#[test]
fn closing_queued_session_marks_stopped_and_never_spawns() {
    let env = SandboxEnv::new();
    let (project, status_file) = single_slot_config(&env);
    let status_path = PathBuf::from(&status_file);
    let runtime = DaemonRuntime::start(&env);
    let mut conn = TestConn::connect(&runtime.socket_path);
    conn.hello();

    let (first_id, _) = create_session(&mut conn, &project, Some("stream slowly"));
    let (second_id, second) = create_session(&mut conn, &project, Some("stream slowly"));
    assert_eq!(session_state(&second), "queued");

    conn.call_ok(
        "sessions.close",
        json!({"session_id": second_id, "kill_process": false}),
    );
    wait_for_state(&mut conn, &second_id, "stopped");

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let status: Option<hive_daemon::notify::StatusFile> = fs::read_to_string(&status_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        if status.is_some_and(|status| {
            status.sessions.iter().any(|session| {
                session.id.as_str() == second_id && session.state.as_str() == "stopped"
            })
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "closed queued session missing as stopped from bar status"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    conn.call_ok("sessions.abort", json!({"session_id": first_id}));
    std::thread::sleep(Duration::from_millis(300));
    wait_for_state(&mut conn, &second_id, "stopped");

    runtime.shutdown();
}
