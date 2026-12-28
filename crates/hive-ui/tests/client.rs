use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_ipc::decode_bytes;
use hive_testkit::{console_binary_path, SandboxEnv, CONSOLE_BANNER};
use hive_ui::client::{ClientEvent, DaemonClient, Wake};

fn start_daemon() -> (
    SandboxEnv,
    std::path::PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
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
    (env, socket_path, handle)
}

fn wait_for_output(
    subscription: &hive_ui::client::EventSubscription,
    needle: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match subscription.recv_timeout(Duration::from_millis(200)) {
            Ok(ClientEvent::SessionEvent { event }) => {
                if event.event == "session.output" {
                    assert_eq!(
                        event.seq, None,
                        "ephemeral output must not carry envelope seq"
                    );
                    assert!(event.data["seq"].as_u64().unwrap_or(0) >= 1);
                    let data = decode_bytes(
                        event.data["data"]
                            .as_str()
                            .expect("base64 console output data"),
                    )
                    .expect("decode console output");
                    if String::from_utf8_lossy(&data).contains(needle) {
                        return true;
                    }
                }
            }
            Ok(ClientEvent::ResyncRequired) => panic!("unexpected resync_required signal"),
            Ok(ClientEvent::Closed) => panic!("subscription closed before output arrived"),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(err) => panic!("subscription channel failed: {err}"),
        }
    }
    false
}

#[test]
fn client_streams_console_output_and_controls_terminal() {
    let (_env, socket_path, handle) = start_daemon();
    let mut client = DaemonClient::connect(&socket_path).expect("connect and hello");

    let subscription = client.subscribe(None).expect("subscribe to events");

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let session = client
        .sessions_create(
            project_dir.path(),
            Some("client test"),
            None,
            None,
            None,
            None,
        )
        .expect("create session");
    let session_id = session.id.as_str().to_owned();

    let sessions = client.sessions_list().expect("list sessions");
    assert!(
        sessions.iter().any(|item| item.id.as_str() == session_id),
        "sessions.list must contain the new session: {sessions:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let snapshot = loop {
        let snapshot = client
            .sessions_terminal(&session_id, Some(80), Some(24))
            .expect("terminal snapshot");
        if snapshot.alive && String::from_utf8_lossy(&snapshot.data).contains(CONSOLE_BANNER) {
            break snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "console did not print banner before timeout: {snapshot:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(snapshot.session_id, session_id);
    assert_eq!(snapshot.cols, 80);
    assert_eq!(snapshot.rows, 24);
    assert_eq!(snapshot.state, "running");
    assert!(snapshot.seq >= 1);

    assert!(
        wait_for_output(&subscription, CONSOLE_BANNER, Duration::from_secs(10)),
        "session.output with the banner was not received"
    );

    client
        .sessions_input(&session_id, b"echo:from-client\r")
        .expect("input round-trip");
    assert!(
        wait_for_output(&subscription, "echo:from-client", Duration::from_secs(10)),
        "console echo after input did not arrive"
    );

    client
        .sessions_resize(&session_id, 90, 30)
        .expect("resize round-trip");
    let snapshot = client
        .sessions_terminal(&session_id, None, None)
        .expect("snapshot after resize");
    assert_eq!(snapshot.cols, 90);
    assert_eq!(snapshot.rows, 30);

    let snapshot = client
        .sessions_terminal(&session_id, Some(100), Some(40))
        .expect("snapshot with resize");
    assert_eq!(snapshot.cols, 100);
    assert_eq!(snapshot.rows, 40);

    client
        .sessions_close(&session_id, true)
        .expect("close round-trip");
    let sessions = client.sessions_list().expect("list after close");
    let closed = sessions
        .iter()
        .find(|item| item.id.as_str() == session_id)
        .expect("closed session remains in history");
    assert_ne!(closed.state.as_str(), "running");
    assert!(
        closed
            .last_error
            .as_deref()
            .is_none_or(|error| !error.to_ascii_lowercase().contains("panic")),
        "unexpected close error: {:?}",
        closed.last_error
    );
    let _ = sessions;

    drop(subscription);

    // The daemon may close the connection before its async writer flushes the reply.
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

#[test]
fn subscribe_with_wake_notifies_when_events_arrive() {
    let (_env, socket_path, handle) = start_daemon();
    let mut client = DaemonClient::connect(&socket_path).expect("connect and hello");
    let wake = Arc::new(Wake::new());
    let subscription = client
        .subscribe_with_wake(None, Arc::clone(&wake))
        .expect("subscribe with wake");

    assert!(
        !wake.wait_timeout(Duration::from_millis(200)),
        "wake flag must stay clear while no daemon event is pending"
    );

    let project_dir = tempfile::tempdir().expect("project tempdir");
    client
        .sessions_create(
            project_dir.path(),
            Some("wake test"),
            None,
            None,
            None,
            None,
        )
        .expect("create session");

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if wake.wait_timeout(Duration::from_millis(50)) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "wake flag was not set after a daemon event"
        );
    }

    match subscription.try_recv().expect("queued daemon event") {
        ClientEvent::SessionEvent { event } => {
            assert!(event.seq.is_some(), "stored event must carry a seq");
        }
        other => panic!("unexpected queued event: {other:?}"),
    }

    drop(subscription);
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

#[test]
fn wake_notifies_waiting_thread_promptly() {
    let wake = Arc::new(Wake::new());
    let waiter = Arc::clone(&wake);
    let handle = std::thread::spawn(move || waiter.wait_timeout(Duration::from_secs(1)));
    // Give the waiter time to block in `wait_timeout` before notifying it.
    std::thread::sleep(Duration::from_millis(20));
    let notified = Instant::now();
    wake.notify();
    let woke = handle.join().expect("waiter thread panicked");
    assert!(
        woke,
        "waiter must report the notification instead of a timeout"
    );
    assert!(
        notified.elapsed() < Duration::from_millis(40),
        "notify must wake the waiter well under 50 ms: {:?}",
        notified.elapsed()
    );
}
