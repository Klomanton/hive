//! fake-module: a deterministic external module process speaking the hive module protocol.
//!
//! JSON-lines on stdin/stdout (UTF-8, one JSON object per line). Sends a `hello` notification on
//! start, then answers each request with either `result` or `error`. Behaviour is selected with
//! `FAKE_MODULE_MODE` (`normal`, `hang-start`, `hang-call`, `crash-start`, `crash-call`,
//! `bad-api-version`, `bad-version`, `wrong-id`). When `FAKE_MODULE_CALL_LOG` is set, one line is
//! appended per process start (`start`), sent `hello` and received request method.

use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

fn main() {
    let code = run();
    std::process::exit(code);
}

fn run() -> i32 {
    log_call("start");
    let mode = std::env::var("FAKE_MODULE_MODE").unwrap_or_else(|_| "normal".to_owned());

    match mode.as_str() {
        "crash-start" => return 3,
        "hang-start" => sleep_forever(),
        _ => {}
    }

    send(&hello(&mode));
    log_call("hello");

    if mode == "hang-call" {
        sleep_forever();
    }

    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(_) => {
                send(&json!({
                    "id": null,
                    "error": {"code": "invalid", "message": "invalid JSON request"}
                }));
                continue;
            }
        };
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        log_call(&method);
        if mode == "crash-call" {
            return 4;
        }
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
        let response = match dispatch(&method, &params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err((code, message)) => json!({
                "id": id,
                "error": {"code": code, "message": message}
            }),
        };
        send(&response);
    }
    0
}

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn hello(mode: &str) -> Value {
    let api_version = if mode == "bad-api-version" { 99 } else { 1 };
    let version = if mode == "bad-version" {
        "not-semver"
    } else {
        "1.2.3"
    };
    let id = if mode == "wrong-id" {
        "someone-else".to_owned()
    } else {
        std::env::var("FAKE_MODULE_ID").unwrap_or_else(|_| "echo".to_owned())
    };
    json!({
        "method": "hello",
        "params": {
            "apiVersion": api_version,
            "id": id,
            "version": version,
            "displayName": "Echo",
            "capabilities": {
                "items": true,
                "actions": true,
                "refresh": false
            }
        }
    })
}

fn send(message: &Value) {
    let Ok(serialized) = serde_json::to_string(message) else {
        return;
    };
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    let _ = writeln!(handle, "{serialized}");
    let _ = handle.flush();
}

fn log_call(method: &str) {
    let Ok(path) = std::env::var("FAKE_MODULE_CALL_LOG") else {
        return;
    };
    let path = PathBuf::from(path);
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let _ = writeln!(file, "{method}");
    let _ = file.flush();
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| value == "1")
}

fn items() -> Vec<Value> {
    vec![
        json!({
            "id": "e-1",
            "title": "Echo one",
            "subtitle": "Board A",
            "state": "todo",
            "labels": ["bug"],
            "updatedAt": 1700000000i64,
            "url": "https://example.test/e-1",
            "truncatedGroup": false
        }),
        json!({
            "id": "e-2",
            "title": "Echo two",
            "subtitle": "Board A",
            "state": "in_progress",
            "labels": ["feature"],
            "updatedAt": 1700000060i64,
            "url": "https://example.test/e-2",
            "truncatedGroup": false
        }),
        json!({
            "id": "e-3",
            "title": "Echo three",
            "subtitle": "Board B",
            "state": "todo",
            "labels": [],
            "updatedAt": 1700000120i64,
            "url": "https://example.test/e-3",
            "truncatedGroup": false
        }),
    ]
}

fn dispatch(method: &str, params: &Value) -> Result<Value, (&'static str, String)> {
    match method {
        "health" => Ok(health()),
        "fetch" => fetch(params),
        "describe" => describe(params),
        "execute" => execute(params),
        "configure" => configure(),
        "attachments" => Err(("unsupported", "attachments not implemented".to_owned())),
        other => Err(("unsupported", format!("unsupported method `{other}`"))),
    }
}

fn health() -> Value {
    if env_flag("FAKE_MODULE_UNAVAILABLE") {
        json!({"status": "unavailable", "reason": "fake cli missing"})
    } else {
        json!({"status": "ready"})
    }
}

fn fetch(params: &Value) -> Result<Value, (&'static str, String)> {
    if env_flag("FAKE_MODULE_FETCH_FAIL") {
        return Err(("unavailable", "fake fetch failure".to_owned()));
    }
    let query = params
        .get("filter")
        .and_then(|filter| filter.get("query"))
        .and_then(Value::as_str)
        .filter(|query| !query.is_empty())
        .map(str::to_lowercase);
    let group = params
        .get("filter")
        .and_then(|filter| filter.get("group"))
        .and_then(Value::as_str)
        .filter(|group| !group.is_empty());

    let items: Vec<Value> = items()
        .into_iter()
        .filter(|item| {
            if let Some(query) = &query {
                let title = item["title"].as_str().unwrap_or_default().to_lowercase();
                let id = item["id"].as_str().unwrap_or_default().to_lowercase();
                if !title.contains(query) && !id.contains(query) {
                    return false;
                }
            }
            if let Some(group) = group {
                if item["subtitle"].as_str() != Some(group) {
                    return false;
                }
            }
            true
        })
        .collect();

    Ok(json!({"items": items, "truncated": false}))
}

fn describe(params: &Value) -> Result<Value, (&'static str, String)> {
    let item_id = params
        .get("itemId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    let Some(item_id) = item_id else {
        return Ok(json!({
            "kind": "tracker",
            "labels": ["bug", "feature"],
            "fields": [],
            "actions": [],
            "rateLimits": {"execute_per_min": 60}
        }));
    };
    let Some(item) = items()
        .into_iter()
        .find(|item| item["id"].as_str() == Some(item_id))
    else {
        return Err(("not_found", format!("item {item_id} not found")));
    };
    Ok(json!({
        "item": item,
        "description": format!("Echo item {item_id}"),
        "fields": [],
        "actions": [
            {
                "id": "comment",
                "label": "Comment",
                "sideEffect": "write",
                "requiresConfirmation": true,
                "fields": [
                    {"id": "text", "label": "Text", "kind": "text", "required": true}
                ],
                "idempotentPer": null,
                "rateLimitPerMin": null
            },
            {
                "id": "status.review",
                "label": "Move to review",
                "sideEffect": "write",
                "requiresConfirmation": true,
                "fields": [],
                "idempotentPer": null,
                "rateLimitPerMin": null
            }
        ]
    }))
}

fn execute(params: &Value) -> Result<Value, (&'static str, String)> {
    if env_flag("FAKE_MODULE_EXECUTE_FAIL") {
        return Err(("failed", "fake execute failure".to_owned()));
    }
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let payload = params.get("payload").cloned().unwrap_or_else(|| json!({}));
    let dry_run = params
        .get("dryRun")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if dry_run {
        Ok(json!({
            "message": format!("dry-run {action}"),
            "dryRun": true,
            "payloadPreview": payload
        }))
    } else {
        Ok(json!({
            "message": format!("done {action}"),
            "dryRun": false,
            "payloadPreview": null
        }))
    }
}

fn configure() -> Result<Value, (&'static str, String)> {
    if env_flag("FAKE_MODULE_REJECT_CONFIG") {
        return Err(("rejected", "fake config rejected".to_owned()));
    }
    Ok(json!({}))
}
