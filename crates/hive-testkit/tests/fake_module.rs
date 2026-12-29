use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};

use hive_testkit::module_binary_path;
use serde_json::{json, Value};

struct Module {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Module {
    fn start_with(envs: &[(&str, &str)]) -> Self {
        let path = module_binary_path().expect("fake-module binary");
        let mut command = Command::new(path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for key in [
            "FAKE_MODULE_MODE",
            "FAKE_MODULE_ID",
            "FAKE_MODULE_CALL_LOG",
            "FAKE_MODULE_UNAVAILABLE",
            "FAKE_MODULE_FETCH_FAIL",
            "FAKE_MODULE_EXECUTE_FAIL",
            "FAKE_MODULE_REJECT_CONFIG",
        ] {
            command.env_remove(key);
        }
        command.envs(envs.iter().copied());
        let mut child = command.spawn().expect("spawn fake-module");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin: Some(stdin),
            stdout,
        }
    }

    fn start(mode: &str) -> Self {
        Self::start_with(&[("FAKE_MODULE_MODE", mode)])
    }

    fn read_json(&mut self) -> Value {
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read response");
        assert!(read > 0, "unexpected EOF from fake-module");
        serde_json::from_str(line.trim()).expect("valid JSON line")
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{message}").expect("write request");
        stdin.flush().expect("flush request");
    }

    fn request(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.send(&json!({"id": id, "method": method, "params": params}));
        self.read_json()
    }

    fn close_stdin(&mut self) {
        self.stdin.take();
    }

    fn wait(&mut self) -> ExitStatus {
        self.child.wait().expect("wait fake-module")
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn normal_mode_handshake_and_methods() {
    let mut module = Module::start_with(&[]);
    let hello = module.read_json();
    assert_eq!(
        hello,
        json!({
            "method": "hello",
            "params": {
                "apiVersion": 1,
                "id": "echo",
                "version": "1.2.3",
                "displayName": "Echo",
                "capabilities": {"items": true, "actions": true, "refresh": false}
            }
        })
    );

    let health = module.request(1, "health", json!({}));
    assert_eq!(health, json!({"id": 1, "result": {"status": "ready"}}));

    let fetch = module.request(
        2,
        "fetch",
        json!({"filter": {"query": null, "group": null}}),
    );
    assert_eq!(fetch["id"], 2);
    assert_eq!(fetch["result"]["truncated"], false);
    let items = fetch["result"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[0],
        json!({
            "id": "e-1",
            "title": "Echo one",
            "subtitle": "Board A",
            "state": "todo",
            "labels": ["bug"],
            "updatedAt": 1700000000i64,
            "url": "https://example.test/e-1",
            "truncatedGroup": false
        })
    );
    assert_eq!(items[1]["id"], "e-2");
    assert_eq!(items[1]["subtitle"], "Board A");
    assert_eq!(items[1]["state"], "in_progress");
    assert_eq!(items[2]["id"], "e-3");
    assert_eq!(items[2]["subtitle"], "Board B");

    let filtered = module.request(
        3,
        "fetch",
        json!({"filter": {"query": "TWO", "group": null}}),
    );
    let ids: Vec<&str> = filtered["result"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["e-2"]);

    let grouped = module.request(
        4,
        "fetch",
        json!({"filter": {"query": "", "group": "Board B"}}),
    );
    let ids: Vec<&str> = grouped["result"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["e-3"]);

    let describe_module = module.request(5, "describe", json!({}));
    assert_eq!(
        describe_module["result"],
        json!({
            "kind": "tracker",
            "labels": ["bug", "feature"],
            "fields": [],
            "actions": [],
            "rateLimits": {"execute_per_min": 60}
        })
    );

    let detail = module.request(6, "describe", json!({"itemId": "e-1"}));
    assert_eq!(detail["result"]["item"], items[0]);
    assert_eq!(detail["result"]["description"], "Echo item e-1");
    assert_eq!(detail["result"]["fields"], json!([]));
    let actions = detail["result"]["actions"].as_array().expect("actions");
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0]["id"], "comment");
    assert_eq!(actions[0]["fields"][0]["kind"], "text");
    assert_eq!(actions[1]["id"], "status.review");

    let missing = module.request(7, "describe", json!({"itemId": "nope"}));
    assert_eq!(missing["id"], 7);
    assert_eq!(missing["error"]["code"], "not_found");
    assert_eq!(missing["error"]["message"], "item nope not found");

    let dry_run = module.request(
        8,
        "execute",
        json!({"action": "comment", "payload": {"text": "hi"}, "dryRun": true}),
    );
    assert_eq!(
        dry_run["result"],
        json!({"message": "dry-run comment", "dryRun": true, "payloadPreview": {"text": "hi"}})
    );

    let execute = module.request(
        9,
        "execute",
        json!({"action": "status.review", "payload": {}, "dryRun": false}),
    );
    assert_eq!(
        execute["result"],
        json!({"message": "done status.review", "dryRun": false, "payloadPreview": null})
    );

    let configure = module.request(10, "configure", json!({"config": {"a": 1}}));
    assert_eq!(configure, json!({"id": 10, "result": {}}));

    let attachments = module.request(11, "attachments", json!({}));
    assert_eq!(attachments["error"]["code"], "unsupported");

    let unknown = module.request(12, "mystery", json!({}));
    assert_eq!(unknown["error"]["code"], "unsupported");

    module.close_stdin();
    assert_eq!(module.wait().code(), Some(0));
}

#[test]
fn crash_start_exits_with_code_three_without_hello() {
    let mut module = Module::start("crash-start");
    let status = module.wait();
    assert_eq!(status.code(), Some(3));
    let mut output = String::new();
    std::io::Read::read_to_string(&mut module.stdout, &mut output).expect("read stdout");
    assert!(output.is_empty(), "stdout = {output:?}");
}

#[test]
fn call_log_records_hello_and_methods() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log_path = dir.path().join("calls.log");
    let log = log_path.to_str().expect("utf8 path");
    let mut module = Module::start_with(&[("FAKE_MODULE_CALL_LOG", log)]);
    module.read_json();
    module.request(1, "health", json!({}));
    module.request(2, "fetch", json!({"filter": {}}));
    module.close_stdin();
    assert_eq!(module.wait().code(), Some(0));

    let contents = std::fs::read_to_string(&log_path).expect("call log");
    let lines: Vec<&str> = contents.lines().collect();
    assert_eq!(lines, vec!["start", "hello", "health", "fetch"]);
}

#[test]
fn hello_modes_report_invalid_handshake_values() {
    let mut bad_api = Module::start("bad-api-version");
    assert_eq!(bad_api.read_json()["params"]["apiVersion"], 99);
    bad_api.close_stdin();
    assert_eq!(bad_api.wait().code(), Some(0));

    let mut bad_version = Module::start("bad-version");
    assert_eq!(bad_version.read_json()["params"]["version"], "not-semver");
    bad_version.close_stdin();
    assert_eq!(bad_version.wait().code(), Some(0));

    let mut wrong_id = Module::start("wrong-id");
    assert_eq!(wrong_id.read_json()["params"]["id"], "someone-else");
    wrong_id.close_stdin();
    assert_eq!(wrong_id.wait().code(), Some(0));
}

#[test]
fn failure_flags_and_id_override() {
    let mut module = Module::start_with(&[
        ("FAKE_MODULE_ID", "custom"),
        ("FAKE_MODULE_UNAVAILABLE", "1"),
        ("FAKE_MODULE_FETCH_FAIL", "1"),
        ("FAKE_MODULE_EXECUTE_FAIL", "1"),
        ("FAKE_MODULE_REJECT_CONFIG", "1"),
    ]);
    assert_eq!(module.read_json()["params"]["id"], "custom");

    let health = module.request(1, "health", json!({}));
    assert_eq!(
        health["result"],
        json!({"status": "unavailable", "reason": "fake cli missing"})
    );

    let fetch = module.request(2, "fetch", json!({"filter": {}}));
    assert_eq!(fetch["error"]["code"], "unavailable");
    assert_eq!(fetch["error"]["message"], "fake fetch failure");

    let execute = module.request(
        3,
        "execute",
        json!({"action": "comment", "payload": {}, "dryRun": true}),
    );
    assert_eq!(execute["error"]["code"], "failed");
    assert_eq!(execute["error"]["message"], "fake execute failure");

    let configure = module.request(4, "configure", json!({"config": {}}));
    assert_eq!(configure["error"]["code"], "rejected");
    assert_eq!(configure["error"]["message"], "fake config rejected");

    module.close_stdin();
    assert_eq!(module.wait().code(), Some(0));
}
