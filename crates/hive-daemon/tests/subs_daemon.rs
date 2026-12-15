use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Event, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path, subs_fixture, SandboxEnv};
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
                "client": "hive-subs-daemon-test",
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

    fn read_event(&mut self) -> Event {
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

fn start_daemon(
    env: &SandboxEnv,
    pi_bin: PathBuf,
    pi_extra_args: Vec<String>,
) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(pi_bin),
        pi_extra_args,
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
    (socket_path, handle)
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

fn write_config(env: &SandboxEnv, agent_dir: &Path) {
    let status_file = env.state_dir().join("status.json");
    fs::write(
        env.config_dir().join("config.toml"),
        format!(
            "[bar]\nstatus_file = \"{}\"\n\n[pi]\nagent_dir = \"{}\"\n",
            status_file.display(),
            agent_dir.display()
        ),
    )
    .expect("write config");
}

fn copy_subs_fixtures(env: &SandboxEnv) -> PathBuf {
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    agent_dir
}

fn write_auth_script(dir: &Path, name: &str, stdout: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("create bin dir");
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{stdout}'\n")).expect("write script");
    let mut permissions = fs::metadata(&path).expect("script metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod script");
    path
}

/// T14 / spec §10: `subs.status` runs `<pi_bin> auth check --provider <p> --json` and maps
/// `ready`/`not_ready` + reason into the provider list.
#[test]
fn subs_status_uses_pi_auth_check_for_provider_readiness() {
    let env = SandboxEnv::new();
    let agent_dir = copy_subs_fixtures(&env);
    write_config(&env, &agent_dir);

    let bin_dir = env.root().join("bin");
    let ready_script = write_auth_script(&bin_dir, "pi-ready", r#"{"ready": true}"#);
    let not_ready_script = write_auth_script(
        &bin_dir,
        "pi-not-ready",
        r#"{"ready": false, "reason": "expired"}"#,
    );

    for (script, expected_readiness, expected_reason) in [
        (ready_script, "ready", None),
        (not_ready_script, "not_ready", Some("expired")),
    ] {
        let (socket_path, handle) = start_daemon(&env, script, Vec::new());
        let mut conn = TestConn::connect(&socket_path);
        conn.hello();

        let result = conn.call_ok("subs.status", json!({"refresh": true}));
        assert_eq!(result["active"]["provider"], "opencode-go");
        assert_eq!(result["fallback"]["provider"], "qwen-token-plan-individual");
        let providers = result["providers"]
            .as_array()
            .unwrap_or_else(|| panic!("providers must be an array: {result}"));
        for provider in ["opencode-go", "qwen-token-plan-individual"] {
            let status = providers
                .iter()
                .find(|status| status["provider"] == provider)
                .unwrap_or_else(|| panic!("{provider} missing from providers: {result}"));
            assert_eq!(
                status["readiness"], expected_readiness,
                "unexpected readiness for {provider}: {status}"
            );
            match expected_reason {
                Some(reason) => assert_eq!(status["reason"], reason, "reason for {provider}"),
                None => assert!(status["reason"].is_null(), "reason = {}", status["reason"]),
            }
        }

        stop_daemon(conn, handle);
    }
}

/// T14 / spec §10: a provider error in the session stream is recorded in the 24 h quota log
/// under the session's model provider and announced with `subs.changed`.
#[test]
fn quota_error_is_recorded_and_publishes_subs_changed() {
    let env = SandboxEnv::new();
    let agent_dir = copy_subs_fixtures(&env);
    write_config(&env, &agent_dir);

    let (socket_path, handle) = start_daemon(
        &env,
        binary_path().expect("fake-pi binary"),
        vec![
            "--scenario".to_owned(),
            scenario_path("quota_error").to_string_lossy().into_owned(),
        ],
    );

    let mut subscriber = TestConn::connect(&socket_path);
    subscriber.hello();
    subscriber.call_ok("events.subscribe", json!({}));

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    let project = tempfile::tempdir().expect("project tempdir");
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "opencode-go/deepseek-v4.1-flash",
            "thinking": "high",
            "initial_prompt": "Trigger quota error",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let reached_error = listed
            .as_array()
            .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"))
            .iter()
            .any(|summary| summary["id"] == session_id && summary["state"] == "error");
        if reached_error {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "session did not reach error state before deadline: {listed}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let result = conn.call_ok("subs.status", json!({}));
    let quota_errors = result["quota_errors"]
        .as_array()
        .unwrap_or_else(|| panic!("quota_errors must be an array: {result}"));
    let error = quota_errors
        .iter()
        .find(|error| error["provider"] == "opencode-go")
        .unwrap_or_else(|| panic!("no opencode-go quota error in {result}"));
    let reason = error["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("quota error needs a reason: {error}"));
    assert!(
        reason.to_lowercase().contains("insufficient balance"),
        "reason = {reason}"
    );
    assert!(
        error["ts"].as_i64().unwrap_or(0) > 0,
        "ts = {}",
        error["ts"]
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_changed = false;
    while Instant::now() < deadline {
        let event = subscriber.read_event();
        if event.event == "subs.changed" {
            assert_eq!(event.data["reason"], "quota_error");
            assert_eq!(event.data["provider"], "opencode-go");
            saw_changed = true;
            break;
        }
    }
    assert!(saw_changed, "subs.changed event was not published");

    drop(subscriber);
    stop_daemon(conn, handle);
}

/// T14 / spec §10: generic provider errors still end the session `error` with `last_error`,
/// but are not recorded in the quota log and do not publish `subs.changed`.
#[test]
fn generic_provider_error_is_not_recorded_as_quota_error() {
    let env = SandboxEnv::new();
    let agent_dir = copy_subs_fixtures(&env);
    write_config(&env, &agent_dir);

    let (socket_path, handle) = start_daemon(
        &env,
        binary_path().expect("fake-pi binary"),
        vec![
            "--scenario".to_owned(),
            scenario_path("generic_provider_error")
                .to_string_lossy()
                .into_owned(),
        ],
    );

    let mut subscriber = TestConn::connect(&socket_path);
    subscriber.hello();
    subscriber.call_ok("events.subscribe", json!({}));

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();
    let project = tempfile::tempdir().expect("project tempdir");
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project.path().to_string_lossy(),
            "model": "opencode-go/deepseek-v4.1-flash",
            "thinking": "high",
            "initial_prompt": "Trigger generic provider error",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let deadline = Instant::now() + Duration::from_secs(8);
    let summary = loop {
        let listed = conn.call_ok("sessions.list", json!({}));
        let summary = listed
            .as_array()
            .unwrap_or_else(|| panic!("sessions.list must return an array: {listed}"))
            .iter()
            .find(|summary| summary["id"] == session_id)
            .cloned()
            .unwrap_or_else(|| panic!("session {session_id} missing from sessions.list"));
        if summary["state"] == "error" {
            break summary;
        }
        assert!(
            Instant::now() < deadline,
            "session did not reach error state before deadline: {summary}"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let last_error = summary["last_error"]
        .as_str()
        .unwrap_or_else(|| panic!("last_error missing: {summary}"));
    assert!(
        last_error.to_lowercase().contains("internal server error"),
        "last_error = {last_error}"
    );

    let result = conn.call_ok("subs.status", json!({}));
    let quota_errors = result["quota_errors"]
        .as_array()
        .unwrap_or_else(|| panic!("quota_errors must be an array: {result}"));
    assert!(
        quota_errors
            .iter()
            .all(|error| error["provider"] != "opencode-go"),
        "generic error was recorded in quota_errors: {result}"
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_error_state = false;
    while Instant::now() < deadline && !saw_error_state {
        let event = subscriber.read_event();
        if event.event == "subs.changed" {
            panic!("generic provider error must not publish subs.changed: {event:?}");
        }
        if event.event == "session.state"
            && event.data["session_id"] == session_id.as_str()
            && event.data["state"] == "error"
        {
            saw_error_state = true;
        }
    }
    assert!(
        saw_error_state,
        "session.state error event was not published"
    );

    drop(subscriber);
    stop_daemon(conn, handle);
}
