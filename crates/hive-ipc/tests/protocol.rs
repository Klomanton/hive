use hive_ipc::event_names;
use hive_ipc::{
    check_protocol, decode_line, encode_line, is_known_method, ErrorCode, Event, HelloParams,
    HelloResult, IpcError, Request, Response, PROTOCOL_VERSION,
};
use serde_json::json;

#[test]
fn request_round_trips_as_one_line() {
    let request = Request::new(
        "req-1",
        "sessions.create",
        json!({"project": "/home/user/work/hive"}),
    );
    let line = encode_line(&request).expect("encode");
    assert!(line.ends_with('\n'));
    assert_eq!(line.matches('\n').count(), 1);
    assert!(!line.contains("\n\n"));

    let decoded: Request = decode_line(&line).expect("decode");
    assert_eq!(decoded, request);
}

#[test]
fn crlf_is_accepted_when_reading() {
    let request = Request::new("req-2", "hello", json!({}));
    let lf = encode_line(&request).expect("encode");
    let crlf = format!("{}\r\n", lf.trim_end_matches('\n'));
    let decoded: Request = decode_line(&crlf).expect("decode CRLF");
    assert_eq!(decoded, request);
}

#[test]
fn response_round_trips_both_shapes() {
    let ok = Response::ok("req-3", json!({"protocol": 1}));
    let decoded: Response = decode_line(&encode_line(&ok).unwrap()).unwrap();
    assert!(decoded.is_ok());
    assert_eq!(decoded.result, Some(json!({"protocol": 1})));
    assert_eq!(decoded.error, None);

    let err = Response::error(
        "req-4",
        IpcError::new(ErrorCode::NotFound, "no such session"),
    );
    let decoded: Response = decode_line(&encode_line(&err).unwrap()).unwrap();
    assert!(!decoded.is_ok());
    assert_eq!(decoded.error.as_ref().unwrap().code, ErrorCode::NotFound);
    assert_eq!(decoded.error.as_ref().unwrap().code.as_str(), "not_found");
}

#[test]
fn event_round_trips_with_sequence() {
    let event = Event::with_seq(
        event_names::SESSION_STATE,
        json!({"session_id": "abc", "state": "running"}),
        42,
    );
    let decoded: Event = decode_line(&encode_line(&event).unwrap()).unwrap();
    assert_eq!(decoded, event);
    assert_eq!(decoded.seq, Some(42));

    let plain = Event::new(event_names::SESSIONS_CREATED, json!({"id": "abc"}));
    let wire = encode_line(&plain).unwrap();
    assert!(!wire.contains("\"seq\""));
}

#[test]
fn unknown_fields_are_tolerated() {
    let request: Request =
        decode_line(r#"{"id":"r1","method":"sessions.list","params":{},"future_field":{"x":1}}"#)
            .expect("request with unknown field");
    assert_eq!(request.method, "sessions.list");

    let response: Response =
        decode_line(r#"{"id":"r1","result":{},"future":true}"#).expect("response with unknown");
    assert!(response.is_ok());

    let event: Event =
        decode_line(r#"{"event":"daemon.error","data":{},"extra":[1,2]}"#).expect("event");
    assert_eq!(event.event, "daemon.error");
}

#[test]
fn malformed_line_is_a_protocol_error() {
    let err = decode_line::<Request>("{not json").expect_err("must fail");
    assert_eq!(err.code, ErrorCode::InvalidRequest);
}

#[test]
fn protocol_mismatch_is_refused() {
    assert!(check_protocol(PROTOCOL_VERSION).is_ok());
    let err = check_protocol(2).expect_err("major 2 is incompatible");
    assert_eq!(err.code, ErrorCode::VersionMismatch);
    assert!(err.message.contains("protocol"));
}

#[test]
fn hello_round_trips() {
    let params = HelloParams {
        client: "hive".to_owned(),
        version: "0.1.0".to_owned(),
        protocol: PROTOCOL_VERSION,
    };
    let request = Request::hello("hello-1", params.clone());
    assert_eq!(request.method, "hello");
    let decoded: HelloParams = serde_json::from_value(request.params).expect("params");
    assert_eq!(decoded, params);

    let result = HelloResult::current();
    assert_eq!(result.protocol, PROTOCOL_VERSION);
    assert!(!result.daemon_version.is_empty());
}

#[test]
fn unknown_method_does_not_panic() {
    assert!(!is_known_method("sessions.future_method"));
    assert!(is_known_method("sessions.prompt"));
}
