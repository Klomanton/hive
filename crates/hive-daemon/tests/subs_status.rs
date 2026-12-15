use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::subs::load_from_agent_dir;
use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path, subs_fixture, SandboxEnv};
use serde_json::{json, Value};

const ACTIVE_PROVIDER: &str = "opencode-go";
const ACTIVE_MODEL: &str = "deepseek-v4.1-flash";
const FALLBACK_PROVIDER: &str = "qwen-token-plan-individual";
const FALLBACK_MODEL: &str = "deepseek-v4.1-flash-1017";
const READINESS_LABELS: [&str; 4] = ["ready", "not_ready", "invalid", "unknown"];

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
                "client": "hive-subs-status-test",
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

fn start_daemon(env: &SandboxEnv) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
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
    (socket_path, handle)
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

/// Spec §10 and §6.1: `subs.status` returns active/fallback subscriptions from the pi agent dir
/// and a readiness list for the providers. Red skeleton until T14.
///
/// Expected result shape (spec-consistent, T14):
/// ```json
/// {
///   "active": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
///   "fallback": {"provider": "qwen-token-plan-individual",
///                "model": "deepseek-v4.1-flash-1017"},
///   "checked_at": 1764999000,
///   "providers": [
///     {"provider": "opencode-go", "readiness": "ready", "reason": null},
///     {"provider": "qwen-token-plan-individual", "readiness": "unknown", "reason": null}
///   ]
/// }
/// ```
/// Readiness values are one of `ready`, `not_ready`, `invalid`, `unknown`.
#[test]
#[ignore = "blocked by T14"]
fn subs_status_reports_active_fallback_and_provider_readiness() {
    let env = SandboxEnv::new();
    let config_dir = env.config_dir();
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    fs::write(
        config_dir.join("config.toml"),
        format!("[pi]\nagent_dir = \"{}\"\n", agent_dir.display()),
    )
    .expect("write config");

    let expected = load_from_agent_dir(&agent_dir);
    assert_eq!(
        expected.active.as_ref().map(|sub| sub.provider.as_str()),
        Some(ACTIVE_PROVIDER)
    );
    assert_eq!(
        expected.fallback.as_ref().map(|sub| sub.provider.as_str()),
        Some(FALLBACK_PROVIDER)
    );
    assert_eq!(expected.checked_at, 1_764_999_000);

    let (socket_path, handle) = start_daemon(&env);
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let result = conn.call_ok("subs.status", json!({"refresh": true}));
    assert_eq!(result["active"]["provider"], ACTIVE_PROVIDER);
    assert_eq!(result["active"]["model"], ACTIVE_MODEL);
    assert_eq!(result["fallback"]["provider"], FALLBACK_PROVIDER);
    assert_eq!(result["fallback"]["model"], FALLBACK_MODEL);
    assert_eq!(result["checked_at"], 1_764_999_000);

    let providers = result["providers"]
        .as_array()
        .unwrap_or_else(|| panic!("providers must be an array: {result}"));
    assert!(
        !providers.is_empty(),
        "providers must include active/fallback providers: {result}"
    );
    for status in providers {
        let provider = status["provider"]
            .as_str()
            .unwrap_or_else(|| panic!("provider status needs a provider: {status}"));
        let readiness = status["readiness"]
            .as_str()
            .unwrap_or_else(|| panic!("provider status needs readiness: {status}"));
        assert!(
            READINESS_LABELS.contains(&readiness),
            "unexpected readiness `{readiness}` for {provider}"
        );
        assert!(
            status["reason"].is_null() || status["reason"].is_string(),
            "reason must be string or null: {status}"
        );
    }
    for expected_provider in [ACTIVE_PROVIDER, FALLBACK_PROVIDER] {
        assert!(
            providers
                .iter()
                .any(|status| status["provider"] == expected_provider),
            "provider {expected_provider} missing from readiness list: {result}"
        );
    }

    stop_daemon(conn, handle);
}

/// Spec §10 / plan T14: a missing agent dir is not an error: `subs.status` returns null
/// active/fallback, `checked_at = 0` and unknown (or empty) provider readiness. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn subs_status_missing_agent_dir_returns_nulls_and_unknown() {
    let env = SandboxEnv::new();
    let config_dir = env.config_dir();
    let missing_agent_dir = env.root().join("agent-missing");
    fs::create_dir_all(&config_dir).expect("create config dir");
    fs::write(
        config_dir.join("config.toml"),
        format!("[pi]\nagent_dir = \"{}\"\n", missing_agent_dir.display()),
    )
    .expect("write config");

    let expected = load_from_agent_dir(&missing_agent_dir);
    assert_eq!(expected.active, None);
    assert_eq!(expected.fallback, None);
    assert_eq!(expected.checked_at, 0);

    let (socket_path, handle) = start_daemon(&env);
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let result = conn.call_ok("subs.status", json!({}));
    assert!(result["active"].is_null(), "active = {}", result["active"]);
    assert!(
        result["fallback"].is_null(),
        "fallback = {}",
        result["fallback"]
    );
    assert_eq!(result["checked_at"], 0);
    let providers = result["providers"]
        .as_array()
        .unwrap_or_else(|| panic!("providers must be an array: {result}"));
    for status in providers {
        assert_eq!(
            status["readiness"], "unknown",
            "missing agent dir must report unknown readiness: {status}"
        );
    }

    stop_daemon(conn, handle);
}
