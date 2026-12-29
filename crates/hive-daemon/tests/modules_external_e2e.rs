//! Daemon-level e2e tests for external module processes, see ADR 0017,
//! `docs/module-protocol.md` and plan v1.1 T78.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Request, Response, PROTOCOL_VERSION};
use hive_store::{ModuleActionStatus, Store};
use hive_testkit::{console_binary_path, module_binary_path, SandboxEnv};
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
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("set read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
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
                "client": "hive-modules-external-e2e-test",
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

fn start_daemon(
    env: SandboxEnv,
) -> (
    SandboxEnv,
    PathBuf,
    PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let socket_path = env.socket_file();
    let db_path = env.db_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(db_path.clone()),
        pi_bin: Some(console_binary_path().expect("fake-console binary")),
        pi_extra_args: Vec::new(),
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
    (env, socket_path, db_path, handle)
}

fn write_config(env: &SandboxEnv, config: &str) {
    fs::write(env.config_dir().join("config.toml"), config).expect("write sandbox config.toml");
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

fn items_array(value: &Value) -> &[Value] {
    if let Some(items) = value.as_array() {
        return items;
    }
    value
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_else(|| panic!("expected item array, got {value}"))
}

fn modules_array(value: &Value) -> &[Value] {
    if let Some(modules) = value.as_array() {
        return modules;
    }
    value
        .get("modules")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_else(|| panic!("expected module array, got {value}"))
}

fn action_result(value: &Value) -> &Value {
    value
        .get("result")
        .filter(|nested| nested.is_object())
        .unwrap_or(value)
}

fn module_entry<'a>(listed: &'a Value, id: &str) -> &'a Value {
    modules_array(listed)
        .iter()
        .find(|module| module["id"] == id)
        .unwrap_or_else(|| panic!("module `{id}` missing from modules.list: {listed}"))
}

fn call_log_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn external_section(id: &str, env_entries: &[String]) -> String {
    let binary = module_binary_path().expect("fake-module binary");
    let env_list = env_entries
        .iter()
        .map(|entry| format!("{entry:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "[modules.external.{id}]\ncommand = {:?}\nargs = []\nenv = [{env_list}]\n",
        binary.to_string_lossy()
    )
}

#[test]
fn external_module_happy_path_over_ipc() {
    let env = SandboxEnv::new();
    let call_log = env.root().join("echo-calls.log");
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\"]\n\n{}",
        external_section(
            "echo",
            &[format!("FAKE_MODULE_CALL_LOG={}", call_log.display())]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let listed = conn.call_ok("modules.list", json!({}));
    let echo = module_entry(&listed, "echo");
    assert_eq!(
        echo["version"], "1.2.3",
        "modules.list must report the version from the hello handshake: {echo}"
    );
    assert_eq!(echo["enabled"], true, "{echo}");
    assert_eq!(echo["display_name"], "Echo", "{echo}");

    let items = conn.call_ok("modules.items", json!({"module": "echo"}));
    let items = items_array(&items);
    assert_eq!(items.len(), 3, "fake module returns three items: {items:?}");
    for id in ["e-1", "e-2", "e-3"] {
        assert!(
            items.iter().any(|item| item["id"] == id),
            "item `{id}` missing: {items:?}"
        );
    }

    let detail = conn.call_ok("modules.item", json!({"module": "echo", "id": "e-1"}));
    assert_eq!(detail["item"]["id"], "e-1");
    let actions = detail["actions"].as_array().expect("actions array");
    let action_ids: Vec<&str> = actions
        .iter()
        .filter_map(|spec| spec["id"].as_str())
        .collect();
    assert!(
        action_ids.contains(&"comment"),
        "comment action missing: {detail}"
    );
    assert!(
        action_ids.contains(&"status.review"),
        "status.review action missing: {detail}"
    );

    let dry_run = conn.call_ok(
        "modules.act",
        json!({
            "module": "echo",
            "id": "e-1",
            "action": "comment",
            "payload": {"text": "hi"},
            "dry_run": true,
        }),
    );
    assert_ne!(
        dry_run["status"], "failed",
        "dry-run must not fail: {dry_run}"
    );
    let result = action_result(&dry_run);
    assert_eq!(result["dryRun"].as_bool(), Some(true), "{dry_run}");
    assert!(
        result["message"]
            .as_str()
            .is_some_and(|message| message.contains("dry-run comment")),
        "dry-run message expected: {dry_run}"
    );

    let performed = conn.call_ok(
        "modules.act",
        json!({
            "module": "echo",
            "id": "e-1",
            "action": "comment",
            "payload": {"text": "hi"},
            "dry_run": false,
        }),
    );
    assert_eq!(
        performed["status"], "done",
        "real action must complete: {performed}"
    );
    let audit_id = performed["audit_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("real action must be audited: {performed}"));

    let store = Store::open(&db_path).expect("open store for audit check");
    let rows = store.module_actions(Some("echo")).expect("module actions");
    let row = rows
        .iter()
        .find(|row| row.id == audit_id)
        .unwrap_or_else(|| panic!("audit row {audit_id} missing: {rows:?}"));
    assert_eq!(row.module, "echo");
    assert_eq!(row.item_id, "e-1");
    assert_eq!(row.action, "comment");
    assert_eq!(row.status, ModuleActionStatus::Done);
    drop(store);

    // The demo module keeps working alongside the external one.
    let demo_items = conn.call_ok("modules.items", json!({"module": "demo"}));
    assert_eq!(items_array(&demo_items).len(), 20);

    let lines = call_log_lines(&call_log);
    for method in ["hello", "fetch", "describe", "execute"] {
        assert!(
            lines.iter().any(|line| line == method),
            "call log missing `{method}`: {lines:?}"
        );
    }

    stop_daemon(conn, handle);
}

#[test]
fn external_module_incompatible_api_version_degrades_only_itself() {
    let env = SandboxEnv::new();
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\"]\n\n{}",
        external_section("echo", &["FAKE_MODULE_MODE=bad-api-version".to_owned()])
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let listed = conn.call_ok("modules.list", json!({}));
    let echo = module_entry(&listed, "echo");
    let health_text = echo["health"].to_string();
    assert!(
        health_text.contains("incompatible api_version"),
        "modules.list must surface the api version mismatch: {echo}"
    );
    assert!(
        health_text.contains("99") && health_text.contains('1'),
        "mismatch must mention both versions: {echo}"
    );

    let failed = conn.call("modules.items", json!({"module": "echo"}));
    let error = failed
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("bad api_version module must not fetch: {failed:?}"));
    assert!(
        error.message.contains("incompatible api_version"),
        "unexpected error message: {error:?}"
    );

    // The daemon and other sources stay alive.
    let demo_items = conn.call_ok("modules.items", json!({"module": "demo"}));
    assert_eq!(items_array(&demo_items).len(), 20);
    conn.call_ok("sessions.list", json!({}));

    stop_daemon(conn, handle);
}

#[test]
fn hanging_external_module_does_not_block_other_connections() {
    let env = SandboxEnv::new();
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\", \"slow\"]\n\n{}{}",
        external_section("echo", &[]),
        external_section(
            "slow",
            &[
                "FAKE_MODULE_MODE=hang-call".to_owned(),
                "FAKE_MODULE_ID=slow".to_owned(),
            ]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut slow_conn = TestConn::connect(&socket_path);
    slow_conn.hello();
    let mut fast_conn = TestConn::connect(&socket_path);
    fast_conn.hello();

    let started = Instant::now();
    let slow = std::thread::spawn(move || {
        let response = slow_conn.call("modules.items", json!({"module": "slow"}));
        (response, started.elapsed())
    });

    // Give the hanging call time to reach the module and block there.
    std::thread::sleep(Duration::from_millis(150));

    let fast_started = Instant::now();
    fast_conn.call_ok("sessions.list", json!({}));
    assert!(
        fast_started.elapsed() < Duration::from_secs(1),
        "sessions.list blocked behind a hanging module: {:?}",
        fast_started.elapsed()
    );
    let demo_started = Instant::now();
    let demo_items = fast_conn.call_ok("modules.items", json!({"module": "demo"}));
    assert!(
        demo_started.elapsed() < Duration::from_secs(1),
        "demo modules.items blocked behind a hanging module: {:?}",
        demo_started.elapsed()
    );
    assert_eq!(items_array(&demo_items).len(), 20);

    let (response, elapsed) = slow.join().expect("slow call thread panicked");
    let error = response
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("hanging module call must fail with a timeout: {response:?}"));
    assert!(
        error.message.contains("timed out"),
        "unexpected timeout error: {error:?}"
    );
    assert!(
        error.message.contains("2.8s"),
        "timeout error must show the effective 2.8s timeout: {error:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(2500),
        "timed out too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(6),
        "timed out too late: {elapsed:?}"
    );

    stop_daemon(fast_conn, handle);
}

#[test]
fn crashing_external_module_isolated_and_respawned_lazily() {
    let env = SandboxEnv::new();
    let call_log = env.root().join("crash-calls.log");
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\", \"crash\"]\n\n{}{}",
        external_section("echo", &[]),
        external_section(
            "crash",
            &[
                "FAKE_MODULE_MODE=crash-call".to_owned(),
                "FAKE_MODULE_ID=crash".to_owned(),
                format!("FAKE_MODULE_CALL_LOG={}", call_log.display()),
            ]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let first = conn.call("modules.items", json!({"module": "crash"}));
    let error = first
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("crashing module must fail: {first:?}"));
    assert!(
        error.message.contains("exited") || error.message.contains("crashed"),
        "crash error must explain the exit: {error:?}"
    );

    // Other modules and sessions survive the crash.
    let echo_items = conn.call_ok("modules.items", json!({"module": "echo"}));
    assert_eq!(items_array(&echo_items).len(), 3);
    let demo_items = conn.call_ok("modules.items", json!({"module": "demo"}));
    assert_eq!(items_array(&demo_items).len(), 20);
    conn.call_ok("sessions.list", json!({}));

    let second = conn.call("modules.items", json!({"module": "crash"}));
    assert!(
        second.error.is_some(),
        "second call must fail again without wedging: {second:?}"
    );

    let lines = call_log_lines(&call_log);
    let hellos = lines.iter().filter(|line| line.as_str() == "hello").count();
    assert!(
        hellos >= 2,
        "a dead module must be respawned lazily on the next call: {lines:?}"
    );

    stop_daemon(conn, handle);
}

#[test]
fn disabled_external_module_is_never_spawned() {
    let env = SandboxEnv::new();
    let call_log = env.root().join("disabled-calls.log");
    let config = format!(
        "[modules]\nenabled = [\"demo\"]\n\n{}",
        external_section(
            "echo",
            &[format!("FAKE_MODULE_CALL_LOG={}", call_log.display())]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let listed = conn.call_ok("modules.list", json!({}));
    let echo = module_entry(&listed, "echo");
    assert_eq!(echo["enabled"], false, "{echo}");

    let failed = conn.call("modules.items", json!({"module": "echo"}));
    let error = failed
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("disabled module must be rejected: {failed:?}"));
    assert!(
        error.message.contains("disabled"),
        "disabled module error expected: {error:?}"
    );

    let logged = call_log.exists() && !fs::read_to_string(&call_log).unwrap_or_default().is_empty();
    assert!(
        !logged,
        "disabled module must never be spawned: {:?}",
        fs::read_to_string(&call_log)
    );

    let demo_items = conn.call_ok("modules.items", json!({"module": "demo"}));
    assert_eq!(items_array(&demo_items).len(), 20);

    stop_daemon(conn, handle);
}

#[test]
fn crash_start_handshake_failure_is_not_sticky_and_retried() {
    let env = SandboxEnv::new();
    let call_log = env.root().join("crash-start-calls.log");
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\"]\n\n{}",
        external_section(
            "echo",
            &[
                "FAKE_MODULE_MODE=crash-start".to_owned(),
                format!("FAKE_MODULE_CALL_LOG={}", call_log.display()),
            ]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    for attempt in 1..=2 {
        let response = conn.call("modules.items", json!({"module": "echo"}));
        let error = response
            .error
            .as_ref()
            .unwrap_or_else(|| panic!("crash-start attempt {attempt} must fail: {response:?}"));
        assert!(
            error.message.contains("exited"),
            "attempt {attempt} must report the exit: {error:?}"
        );
        assert!(
            !error.message.contains("incompatible") && !error.message.contains("semver"),
            "crash-start must not become a sticky handshake error: {error:?}"
        );
    }

    let lines = call_log_lines(&call_log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "start").count(),
        2,
        "each call must spawn the module again: {lines:?}"
    );

    stop_daemon(conn, handle);
}

#[test]
fn hang_start_handshake_times_out_and_next_call_respawns() {
    let env = SandboxEnv::new();
    let call_log = env.root().join("hang-start-calls.log");
    let config = format!(
        "[modules]\nenabled = [\"demo\", \"echo\"]\n\n{}",
        external_section(
            "echo",
            &[
                "FAKE_MODULE_MODE=hang-start".to_owned(),
                format!("FAKE_MODULE_CALL_LOG={}", call_log.display()),
            ]
        )
    );
    write_config(&env, &config);
    let (_env, socket_path, _db_path, handle) = start_daemon(env);

    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    for attempt in 1..=2 {
        let started = Instant::now();
        let response = conn.call("modules.items", json!({"module": "echo"}));
        let elapsed = started.elapsed();
        let error = response
            .error
            .as_ref()
            .unwrap_or_else(|| panic!("hang-start attempt {attempt} must time out: {response:?}"));
        assert!(
            error.message.contains("timed out") && error.message.contains("2.8s"),
            "attempt {attempt} must report the effective timeout: {error:?}"
        );
        assert!(
            !error.message.contains("incompatible"),
            "hang-start must not become a sticky handshake error: {error:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(2500) && elapsed < Duration::from_secs(5),
            "attempt {attempt} timeout out of range: {elapsed:?}"
        );
    }

    let lines = call_log_lines(&call_log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "start").count(),
        2,
        "second call must start a fresh process: {lines:?}"
    );

    stop_daemon(conn, handle);
}
