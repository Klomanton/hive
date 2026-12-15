use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_daemon::DaemonError;
use hive_testkit::{binary_path, scenario_path, SandboxEnv};
use hive_ui::client::{ClientEvent, DaemonClient};
use serde_json::Value;

fn start_daemon(
    scenario: &str,
) -> (
    SandboxEnv,
    std::path::PathBuf,
    JoinHandle<Result<(), DaemonError>>,
) {
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(binary_path().expect("fake-pi binary")),
        pi_extra_args: vec![
            "--scenario".to_owned(),
            scenario_path(scenario).to_string_lossy().into_owned(),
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
    (env, socket_path, handle)
}

#[test]
fn client_talks_to_daemon_and_streams_events() {
    let (_env, socket_path, handle) = start_daemon("basic_run");
    let mut client = DaemonClient::connect(&socket_path).expect("connect and hello");

    let subscription = client.subscribe(None).expect("subscribe to events");

    let project_dir = tempfile::tempdir().expect("project tempdir");
    let session = client
        .sessions_create(
            project_dir.path(),
            Some("client test"),
            Some("fake/model"),
            Some("high"),
            None,
        )
        .expect("create session");
    let session_id = session.id.as_str().to_owned();

    let sessions = client.sessions_list().expect("list sessions");
    assert!(
        sessions.iter().any(|item| item.id.as_str() == session_id),
        "sessions.list must contain the new session: {sessions:?}"
    );

    client
        .sessions_prompt(&session_id, "Say hello")
        .expect("prompt round-trip");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_message = false;
    let mut saw_any_event = false;
    while Instant::now() < deadline && !saw_message {
        match subscription.recv_timeout(Duration::from_millis(250)) {
            Ok(ClientEvent::SessionEvent { event }) => {
                assert!(event.seq.is_some(), "subscription event must carry seq");
                saw_any_event = true;
                let event_session = event.data.get("session_id").and_then(Value::as_str);
                if event.event == "session.message" && event_session == Some(session_id.as_str()) {
                    saw_message = true;
                }
            }
            Ok(ClientEvent::ResyncRequired) => panic!("unexpected resync_required signal"),
            Ok(ClientEvent::Closed) => panic!("subscription closed before the session event"),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(err) => panic!("subscription channel failed: {err}"),
        }
    }
    assert!(saw_any_event, "no events reached the subscription");
    assert!(
        saw_message,
        "session.message for {session_id} did not arrive in time"
    );

    client
        .sessions_abort(&session_id)
        .expect("abort round-trip");
    client
        .sessions_close(&session_id, false)
        .expect("close round-trip");

    drop(subscription);

    // The daemon may close the connection before its async writer flushes the reply.
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}
