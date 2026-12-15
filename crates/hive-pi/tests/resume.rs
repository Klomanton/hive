use std::fs;
use std::path::PathBuf;

use hive_pi::resume::{parse_session_file, resume_args, ResumeError};
use hive_pi::SpawnOptions;
use hive_testkit::{read_lines, write_session_file};
use serde_json::json;

fn sample_messages() -> Vec<serde_json::Value> {
    vec![
        json!({"role": "user", "content": "Say hello", "timestamp": 1765000000000_i64}),
        json!({
            "role": "assistant",
            "content": [{"type": "text", "text": "Hello"}],
            "stopReason": "stop",
            "timestamp": 1765000000001_i64,
        }),
    ]
}

/// Spec §5.1 / T11: a session file written by `write_session_file` parses back into the header
/// fields and message list. Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn parses_session_file_written_by_testkit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sessions/session.jsonl");
    let messages = sample_messages();
    write_session_file(&path, "uuid-1", "/home/user/work/hive", &messages).expect("write");

    let resumed = parse_session_file(&path).expect("parse session");
    assert_eq!(resumed.session_id, "uuid-1");
    assert_eq!(resumed.cwd.as_deref(), Some("/home/user/work/hive"));
    assert_eq!(resumed.messages, messages);
}

/// T11: unknown entry types and blank lines between messages are skipped. Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn skips_unknown_entries_and_blank_lines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("session.jsonl");
    let messages = sample_messages();
    write_session_file(&path, "uuid-2", "/tmp/project", &messages).expect("write");

    let mut lines = read_lines(&path).expect("read lines");
    lines.insert(1, r#"{"type":"custom_note","note":"ignored"}"#.to_owned());
    lines.insert(2, String::new());
    fs::write(&path, format!("{}\n", lines.join("\n"))).expect("rewrite");

    let resumed = parse_session_file(&path).expect("parse session");
    assert_eq!(resumed.session_id, "uuid-2");
    assert_eq!(resumed.messages, messages);
}

/// Spec §14 / T11: a missing or deleted session file is reported as unavailable history.
/// Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn missing_session_file_is_unavailable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("missing.jsonl");

    let err = parse_session_file(&path).expect_err("missing file must fail");
    assert!(matches!(err, ResumeError::Unavailable(_)), "err = {err:?}");
}

/// T11: malformed JSON or a header that is not `type:"session"` is invalid. Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn malformed_header_is_invalid() {
    let dir = tempfile::tempdir().expect("tempdir");

    let bad_json = dir.path().join("bad-json.jsonl");
    fs::write(&bad_json, "{not json\n").expect("write bad json");
    let err = parse_session_file(&bad_json).expect_err("bad JSON must fail");
    assert!(matches!(err, ResumeError::Invalid(_)), "err = {err:?}");

    let not_session = dir.path().join("not-session.jsonl");
    fs::write(
        &not_session,
        "{\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
    )
    .expect("write non-session header");
    let err = parse_session_file(&not_session).expect_err("non-session header must fail");
    assert!(matches!(err, ResumeError::Invalid(_)), "err = {err:?}");
}

/// Spec §5.1 / T11: resume uses `--session <path>` instead of `--session-id`. Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn resume_args_use_session_flag() {
    let path = PathBuf::from("/tmp/sessions/s.jsonl");
    assert_eq!(
        resume_args(&path),
        vec!["--session".to_owned(), "/tmp/sessions/s.jsonl".to_owned()]
    );
}

/// Spec §5.1 / T11: default spawn options have no session file; resume sets it and the argv
/// carries `--session` rather than `--session-id`.
#[test]
fn spawn_options_resume_use_session_file() {
    let default = SpawnOptions::default();
    assert_eq!(default.session_file, None);

    let resumed = SpawnOptions {
        session_file: Some(PathBuf::from("/tmp/sessions/s.jsonl")),
        ..SpawnOptions::default()
    };
    let args = resumed.args();
    assert!(args
        .windows(2)
        .any(|pair| pair == ["--session", "/tmp/sessions/s.jsonl"]));
    assert!(!args.iter().any(|arg| arg == "--session-id"));
}
