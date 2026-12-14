use std::fs;
use std::path::Path;

use hive_testkit::{
    fixture_path, fixtures_dir, pi_fixture, read_lines, scenario_path, write_session_file,
};
use serde_json::{json, Value};

fn assert_jsonl(path: &Path) -> Vec<Value> {
    let lines = read_lines(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    assert!(!lines.is_empty(), "{} is empty", path.display());
    lines
        .iter()
        .map(|line| {
            serde_json::from_str::<Value>(line)
                .unwrap_or_else(|err| panic!("{}: invalid JSON line {line}: {err}", path.display()))
        })
        .collect()
}

fn assert_json_file(path: &Path) -> Value {
    let text =
        fs::read_to_string(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("{}: invalid JSON: {err}", path.display()))
}

#[test]
fn all_pi_event_fixtures_parse() {
    let dir = fixtures_dir().join("pi");
    let mut files = 0;
    for entry in fs::read_dir(&dir).expect("read pi fixtures") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        files += 1;
        assert_jsonl(&path);
    }
    assert!(
        files >= 5,
        "expected at least five pi fixtures, got {files}"
    );

    // The forward-compatibility fixture must contain an event unknown to the schema.
    let unknown = assert_jsonl(&pi_fixture("unknown_event"));
    assert!(unknown.iter().any(|record| {
        record["type"]
            .as_str()
            .is_some_and(|kind| kind == "future_extension_event")
    }));
}

#[test]
fn all_scenarios_parse() {
    let dir = fixtures_dir().join("scenarios");
    let mut names = Vec::new();
    for entry in fs::read_dir(&dir).expect("read scenarios") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let scenario = hive_testkit::Scenario::load(&path)
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        names.push(scenario.name);
    }
    for expected in [
        "basic_run",
        "ask_user",
        "quota_error",
        "slow_stream",
        "crash",
        "echo_state",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "scenario {expected} is missing"
        );
    }
    assert!(scenario_path("basic_run").is_file());
}

#[test]
fn nexus_and_trello_fixtures_parse() {
    for name in ["nexus/tasks_week.json", "nexus/task_show.json"] {
        let value = assert_json_file(&fixture_path(name));
        assert!(value.get("task").is_some() || value.get("tasks").is_some());
    }
    for name in [
        "trello/boards.json",
        "trello/lists.json",
        "trello/cards.json",
    ] {
        assert_json_file(&fixture_path(name));
    }
}

#[test]
fn ipc_fixtures_parse() {
    let dir = fixtures_dir().join("ipc");
    let mut files = 0;
    for entry in fs::read_dir(&dir).expect("read ipc fixtures") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        files += 1;
        let records = assert_jsonl(&path);
        for record in records {
            let is_request = record.get("method").is_some();
            let is_response = record.get("result").is_some() || record.get("error").is_some();
            let is_event = record.get("event").is_some();
            assert!(
                is_request || is_response || is_event,
                "{}: unrecognized record {record}",
                path.display()
            );
        }
    }
    assert!(
        files >= 4,
        "expected at least four ipc fixtures, got {files}"
    );
}

#[test]
fn session_file_helper_writes_a_resumable_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sessions/session.jsonl");
    let messages = [
        json!({"role": "user", "content": "Say hello", "timestamp": 1765000000000_i64}),
        json!({"role": "assistant", "content": [{"type": "text", "text": "Hello"}], "stopReason": "stop", "timestamp": 1765000000001_i64}),
    ];
    write_session_file(&path, "uuid-1", "/home/user/work/hive", &messages).expect("write");

    let lines = read_lines(&path).expect("read");
    assert_eq!(lines.len(), 3);

    let header: Value = serde_json::from_str(&lines[0]).expect("header");
    assert_eq!(header["type"], "session");
    assert_eq!(header["version"], 3);
    assert_eq!(header["id"], "uuid-1");
    assert_eq!(header["cwd"], "/home/user/work/hive");

    let first: Value = serde_json::from_str(&lines[1]).expect("first entry");
    assert_eq!(first["type"], "message");
    assert_eq!(first["parentId"], Value::Null);
    assert_eq!(first["message"]["role"], "user");

    let second: Value = serde_json::from_str(&lines[2]).expect("second entry");
    assert_eq!(second["parentId"], first["id"]);
    assert_eq!(second["message"]["role"], "assistant");
}
