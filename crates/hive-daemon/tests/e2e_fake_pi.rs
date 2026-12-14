use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use hive_ipc::{decode_line, encode_line, Event, HelloResult, Request, Response, PROTOCOL_VERSION};
use hive_testkit::{binary_path, scenario_path};
use serde_json::json;

/// Spec §4 / T6: the daemon serves the unix socket, creates a session with fake-pi and streams
/// its events to a subscriber.
#[test]
fn creates_session_over_unix_socket_and_streams_events() {
    let dir = tempfile::tempdir().expect("tempdir");
    let socket_path = dir.path().join("hived.sock");
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(dir.path().join("hive.db")),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path("basic_run").to_string_lossy().into_owned(),
        ],
    };

    let handle = std::thread::spawn(move || hive_daemon::run(options));

    // Wait for the socket to appear (the daemon has not implemented it yet).
    let deadline = Instant::now() + Duration::from_secs(2);
    while !socket_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        socket_path.exists(),
        "hived did not create {}",
        socket_path.display()
    );

    let stream = UnixStream::connect(&socket_path).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut writer = stream.try_clone().expect("clone stream");
    let mut reader = BufReader::new(stream);

    let hello = Request::hello(
        "hello-1",
        hive_ipc::HelloParams {
            client: "hive-test".to_owned(),
            version: "0.1.0".to_owned(),
            protocol: PROTOCOL_VERSION,
        },
    );
    write_request(&mut writer, &hello);
    let hello: Response = read_response(&mut reader);
    assert!(hello.is_ok());
    let result: HelloResult =
        serde_json::from_value(hello.result.expect("hello result")).expect("hello result");
    assert_eq!(result.protocol, PROTOCOL_VERSION);

    let create = Request::new(
        "create-1",
        "sessions.create",
        json!({
            "project": dir.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "initial_prompt": "Say hello",
        }),
    );
    write_request(&mut writer, &create);
    let created: Response = read_response(&mut reader);
    assert!(created.is_ok(), "sessions.create failed: {created:?}");

    let subscribe = Request::new("sub-1", "events.subscribe", json!({}));
    write_request(&mut writer, &subscribe);
    let subscribed = read_response(&mut reader);
    assert!(
        subscribed.is_ok(),
        "events.subscribe failed: {subscribed:?}"
    );

    let mut saw_done = false;
    for _ in 0..50 {
        let event: Event = decode_line(&read_line(&mut reader)).expect("event");
        if event.event == "session.state" && event.data["state"] == "done" {
            saw_done = true;
            break;
        }
    }
    assert!(saw_done, "no terminal session.state event observed");

    // Stop the daemon through the protocol and wait for its thread to finish.
    let shutdown = Request::new("shutdown-1", "daemon.shutdown", json!({}));
    write_request(&mut writer, &shutdown);
    let response = read_response(&mut reader);
    assert!(response.is_ok(), "daemon.shutdown failed: {response:?}");
    let result = handle.join().expect("daemon thread");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
    assert!(
        !socket_path.exists(),
        "socket file must be removed on shutdown"
    );
}

fn write_request(stream: &mut UnixStream, request: &Request) {
    let line = encode_line(request).expect("encode");
    stream.write_all(line.as_bytes()).expect("write request");
    stream.flush().expect("flush");
}

fn read_line(reader: &mut BufReader<UnixStream>) -> String {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read line");
    line
}

fn read_response(reader: &mut BufReader<UnixStream>) -> Response {
    let line = read_line(reader);
    decode_line(&line).expect("decode response")
}
