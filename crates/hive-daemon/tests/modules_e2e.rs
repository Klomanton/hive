use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::{decode_line, encode_line, Request, Response, PROTOCOL_VERSION};
use hive_store::{ModuleActionStatus, Store};
use hive_testkit::{binary_path, repo_root, scenario_path, SandboxEnv};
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
                "client": "hive-modules-e2e-test",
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

fn start_daemon() -> (
    SandboxEnv,
    PathBuf,
    PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let db_path = env.db_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(db_path.clone()),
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
    (env, socket_path, db_path, handle)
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

#[test]
fn modules_list_items_item_and_configure_over_ipc() {
    let (_env, socket_path, _db_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let listed = conn.call_ok("modules.list", json!({}));
    let modules = modules_array(&listed);
    let demo = modules
        .iter()
        .find(|module| module["id"] == "demo")
        .unwrap_or_else(|| panic!("demo module missing from modules.list: {listed}"));
    assert_eq!(demo["version"], "1.0.0");
    assert_eq!(demo["enabled"], true);

    let items = conn.call_ok("modules.items", json!({"module": "demo"}));
    let items = items_array(&items);
    assert_eq!(items.len(), 20);
    assert!(items.iter().any(|item| item["id"] == "demo-1"), "{items:?}");
    assert!(
        items.iter().any(|item| item["id"] == "demo-error"),
        "demo-error missing from items"
    );

    let detail = conn.call_ok("modules.item", json!({"module": "demo", "id": "demo-1"}));
    assert_eq!(detail["item"]["id"], "demo-1");
    assert!(
        detail["description"]
            .as_str()
            .is_some_and(|description| !description.is_empty()),
        "description missing: {detail}"
    );
    assert_eq!(
        detail["actions"].as_array().map(Vec::len),
        Some(3),
        "demo-1 must expose three actions: {detail}"
    );

    let error_detail = conn.call_ok(
        "modules.item",
        json!({"module": "demo", "id": "demo-error"}),
    );
    assert_eq!(error_detail["item"]["id"], "demo-error");
    assert!(
        error_detail["description"]
            .as_str()
            .is_some_and(|description| !description.is_empty()),
        "demo-error must still be described: {error_detail}"
    );

    let configured = conn.call(
        "modules.configure",
        json!({
            "module": "demo",
            "config": {"items_per_refresh": 0},
        }),
    );
    let error = configured
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("invalid config must fail: {configured:?}"));
    assert!(!error.message.is_empty());

    stop_daemon(conn, handle);
}

#[test]
fn demo_module_items_contract() {
    let (_env, socket_path, _db_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let fetched = conn.call_ok("modules.items", json!({"module": "demo"}));
    let items = items_array(&fetched);
    assert_eq!(items.len(), 20, "demo module must return 20 fixture items");
    assert!(items.iter().any(|item| item["id"] == "demo-error"));
    let sample = items
        .iter()
        .find(|item| item["id"] == "demo-2")
        .expect("demo-2 item");
    assert!(
        sample["updatedAt"].is_number(),
        "camelCase updatedAt: {sample}"
    );
    assert!(
        sample["truncatedGroup"].is_boolean(),
        "camelCase truncatedGroup: {sample}"
    );
    let object = sample.as_object().expect("item object");
    assert!(!object.contains_key("updated_at"));
    assert!(!object.contains_key("truncated_group"));

    let detail = conn.call_ok("modules.item", json!({"module": "demo", "id": "demo-1"}));
    let actions = detail["actions"].as_array().expect("actions array");
    assert_eq!(actions.len(), 3);
    for action in ["status.in_progress", "status.review", "comment"] {
        assert!(
            actions.iter().any(|spec| spec["id"] == action),
            "action `{action}` missing: {detail}"
        );
    }

    let error_detail = conn.call_ok(
        "modules.item",
        json!({"module": "demo", "id": "demo-error"}),
    );
    assert_eq!(error_detail["item"]["id"], "demo-error");
    assert!(error_detail["description"].as_str().is_some());

    stop_daemon(conn, handle);
}

#[test]
fn modules_act_dry_run_errors_and_degradation() {
    let (_env, socket_path, db_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let created = conn.call_ok(
        "sessions.create",
        json!({
            "project": project_dir.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let before = conn.call_ok("modules.item", json!({"module": "demo", "id": "demo-1"}));
    let before_state = before["item"]["state"].clone();

    let dry_run = conn.call_ok(
        "modules.act",
        json!({
            "module": "demo",
            "id": "demo-1",
            "action": "status.in_progress",
            "payload": {"item_id": "demo-1"},
            "dry_run": true,
        }),
    );
    assert_eq!(
        action_result(&dry_run)["dryRun"].as_bool(),
        Some(true),
        "dry-run result must report dryRun=true: {dry_run}"
    );

    let after = conn.call_ok("modules.item", json!({"module": "demo", "id": "demo-1"}));
    assert_eq!(
        after["item"]["state"], before_state,
        "dry-run must not change item state"
    );

    let missing_text = conn.call(
        "modules.act",
        json!({
            "module": "demo",
            "id": "demo-1",
            "action": "comment",
            "payload": {"item_id": "demo-1"},
            "dry_run": false,
        }),
    );
    assert!(
        missing_text.error.is_some(),
        "comment without text must return an error: {missing_text:?}"
    );

    let failed = conn.call(
        "modules.act",
        json!({
            "module": "demo",
            "id": "demo-error",
            "action": "status.in_progress",
            "payload": {"item_id": "demo-error"},
            "dry_run": false,
        }),
    );
    if let Some(error) = &failed.error {
        assert!(!error.message.is_empty());
    } else {
        let result = failed.result.as_ref().expect("act result");
        let status = action_result(result)
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert_eq!(status, "failed", "demo-error must fail: {failed:?}");
    }

    let store = Store::open(&db_path).expect("open store for audit check");
    let actions = store.module_actions(Some("demo")).expect("module actions");
    assert!(
        actions
            .iter()
            .any(|row| { row.item_id == "demo-error" && row.status == ModuleActionStatus::Failed }),
        "demo-error audit row must be failed: {actions:?}"
    );

    let snapshot = conn.call_ok("state.snapshot", json!({}));
    assert!(snapshot["projects"].is_array(), "snapshot = {snapshot}");
    let sessions = snapshot["sessions"]
        .as_array()
        .expect("snapshot sessions array");
    assert!(
        sessions.iter().any(|session| session["id"] == session_id),
        "session must survive module failure: {snapshot}"
    );
    assert!(conn.call_ok("projects.list", json!({})).is_array());

    drop(store);
    stop_daemon(conn, handle);
}

#[test]
fn kernel_does_not_branch_on_demo_module_id() {
    let root = repo_root();
    for relative in [
        "crates/hive-core/src",
        "crates/hive-pi/src",
        "crates/hive-ipc/src",
        "crates/hive-store/src",
    ] {
        for file in rust_files(&root.join(relative)) {
            if relative == "crates/hive-core/src"
                && file.file_name().is_some_and(|name| name == "config.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("read source file");
            assert!(
                !text.contains("demo"),
                "kernel source must not mention demo: {}",
                file.display()
            );
        }
    }

    for file in rust_files(&root.join("crates/hive-daemon/src")) {
        if file.ends_with("modules/mod.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("read daemon source file");
        assert!(
            !text.contains("demo"),
            "daemon must not branch on demo module id: {}",
            file.display()
        );
    }
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = std::fs::read_dir(&current)
            .unwrap_or_else(|err| panic!("read_dir {}: {err}", current.display()));
        for entry in entries {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn modules_act_rejects_payload_item_id_mismatch() {
    let (_env, socket_path, _db_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    for payload in [json!({"item_id": "demo-7"}), json!({"itemId": "demo-7"})] {
        let response = conn.call(
            "modules.act",
            json!({
                "module": "demo",
                "id": "demo-1",
                "action": "status.in_progress",
                "payload": payload,
                "dry_run": true,
            }),
        );
        let error = response
            .error
            .as_ref()
            .unwrap_or_else(|| panic!("mismatched payload item id must be rejected: {response:?}"));
        assert_eq!(error.code, hive_ipc::ErrorCode::InvalidRequest);
        assert!(
            error.message.contains("does not match"),
            "readable mismatch error expected: {error:?}"
        );
    }

    let dry_run = conn.call_ok(
        "modules.act",
        json!({
            "module": "demo",
            "id": "demo-1",
            "action": "status.in_progress",
            "payload": {"item_id": "demo-1"},
            "dry_run": true,
        }),
    );
    assert_eq!(action_result(&dry_run)["dryRun"].as_bool(), Some(true));

    stop_daemon(conn, handle);
}

#[test]
fn successful_write_invalidates_module_items_cache() {
    let (_env, socket_path, _db_path, handle) = start_daemon();
    let mut conn = TestConn::connect(&socket_path);
    conn.hello();

    let before = conn.call_ok("modules.items", json!({"module": "demo"}));
    let before_item = items_array(&before)
        .iter()
        .find(|item| item["id"] == "demo-1")
        .expect("demo-1 in initial cache")
        .clone();
    assert_eq!(before_item["state"], "todo");

    let acted = conn.call_ok(
        "modules.act",
        json!({
            "module": "demo",
            "id": "demo-1",
            "action": "status.in_progress",
            "payload": {"item_id": "demo-1"},
            "dry_run": false,
        }),
    );
    assert_eq!(action_result(&acted)["dryRun"].as_bool(), Some(false));

    let after = conn.call_ok("modules.items", json!({"module": "demo"}));
    let after_item = items_array(&after)
        .iter()
        .find(|item| item["id"] == "demo-1")
        .expect("demo-1 after write");
    assert_eq!(
        after_item["state"], "in_progress",
        "successful write must invalidate cached items: {after}"
    );

    stop_daemon(conn, handle);
}
