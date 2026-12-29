use std::collections::BTreeSet;

use hive_ipc::event_names;
use hive_ipc::methods::*;
use hive_ipc::{decode_line, encode_line, is_known_method, Request, METHODS};
use serde_json::json;

/// The console protocol exposes exactly these 30 methods.
const SPEC_METHODS: &[&str] = &[
    "hello",
    "projects.list",
    "projects.add",
    "projects.remove",
    "sessions.list",
    "sessions.create",
    "sessions.resume",
    "sessions.prompt",
    "sessions.steer",
    "sessions.follow_up",
    "sessions.abort",
    "sessions.close",
    "sessions.messages",
    "sessions.set_model",
    "sessions.set_thinking",
    "sessions.rename",
    "sessions.terminal",
    "sessions.input",
    "sessions.resize",
    "state.snapshot",
    "events.subscribe",
    "subs.status",
    "modules.list",
    "modules.items",
    "modules.item",
    "modules.act",
    "modules.configure",
    "settings.apply",
    "notify.test",
    "daemon.shutdown",
];

/// Console protocol events.
const SPEC_EVENTS: &[&str] = &[
    "sessions.created",
    "sessions.updated",
    "sessions.removed",
    "session.output",
    "session.state",
    "session.queue",
    "modules.items_updated",
    "modules.state",
    "subs.changed",
    "daemon.error",
];

#[test]
fn methods_match_spec_section_6_1_exactly() {
    assert_eq!(METHODS.len(), 30, "METHODS must contain 30 methods");
    let known: BTreeSet<&str> = METHODS.iter().copied().collect();
    assert_eq!(
        known.len(),
        METHODS.len(),
        "METHODS must not contain duplicates"
    );
    let expected: BTreeSet<&str> = SPEC_METHODS.iter().copied().collect();
    assert_eq!(known, expected);
    for method in SPEC_METHODS {
        assert!(is_known_method(method), "{method} must be known");
    }
    assert!(!is_known_method("sessions.future_method"));
    assert!(!is_known_method(""));
}

#[test]
fn method_constants_equal_their_wire_names() {
    assert_eq!(METHOD_HELLO, "hello");
    assert_eq!(METHOD_PROJECTS_LIST, "projects.list");
    assert_eq!(METHOD_PROJECTS_ADD, "projects.add");
    assert_eq!(METHOD_PROJECTS_REMOVE, "projects.remove");
    assert_eq!(METHOD_SESSIONS_FOLLOW_UP, "sessions.follow_up");
    assert_eq!(METHOD_SESSIONS_TERMINAL, "sessions.terminal");
    assert_eq!(METHOD_SESSIONS_INPUT, "sessions.input");
    assert_eq!(METHOD_SESSIONS_RESIZE, "sessions.resize");
    assert_eq!(METHOD_STATE_SNAPSHOT, "state.snapshot");
    assert_eq!(METHOD_EVENTS_SUBSCRIBE, "events.subscribe");
    assert_eq!(METHOD_SUBS_STATUS, "subs.status");
    assert_eq!(METHOD_MODULES_ACT, "modules.act");
    assert_eq!(METHOD_MODULES_CONFIGURE, "modules.configure");
    assert_eq!(METHOD_SETTINGS_APPLY, "settings.apply");
    assert_eq!(METHOD_NOTIFY_TEST, "notify.test");
    assert_eq!(METHOD_DAEMON_SHUTDOWN, "daemon.shutdown");
}

#[test]
fn event_names_match_spec_section_6_2_exactly() {
    assert_eq!(event_names::ALL.len(), 10, "ALL must contain 10 events");
    let actual: BTreeSet<&str> = event_names::ALL.iter().copied().collect();
    assert_eq!(
        actual.len(),
        event_names::ALL.len(),
        "ALL must not contain duplicates"
    );
    let expected: BTreeSet<&str> = SPEC_EVENTS.iter().copied().collect();
    assert_eq!(actual, expected);
}

#[test]
fn every_method_survives_request_round_trip() {
    for (index, method) in METHODS.iter().enumerate() {
        let request = Request::new(format!("req-{index}"), *method, json!({}));
        let line = encode_line(&request).expect("encode request");
        assert!(
            line.ends_with('\n'),
            "encoded request must end with a newline: {line:?}"
        );
        let decoded: Request = decode_line(&line).expect("decode request");
        assert_eq!(decoded, request, "round trip failed for {method}");
    }
}

#[test]
fn base64_helpers_round_trip_and_reject_invalid() {
    for bytes in [
        b"".as_slice(),
        b"hello world",
        b"\x1b[31mRED\x1b[0m\r\n",
        &[0u8, 255, 128, 1, 2, 3],
    ] {
        let encoded = hive_ipc::encode_bytes(bytes);
        let decoded = hive_ipc::decode_bytes(&encoded).expect("decode round trip");
        assert_eq!(decoded, bytes);
    }
    assert_eq!(hive_ipc::encode_bytes(b"foo"), "Zm9v");
    let err = hive_ipc::decode_bytes("not base64 !!!").expect_err("invalid base64 must fail");
    assert_eq!(err.code, hive_ipc::ErrorCode::InvalidRequest);
}
