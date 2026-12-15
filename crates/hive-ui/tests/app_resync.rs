//! Seq-gap resync flow: snapshot refresh and resubscribe with `since` (spec §6).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_ui::app::{App, Message};
use hive_ui::i18n;
use serde_json::{json, Value};
use tempfile::TempDir;

struct FakeDaemon {
    _dir: TempDir,
    socket: PathBuf,
    subscribe_since: Arc<Mutex<Vec<Option<u64>>>>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl FakeDaemon {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("hived.sock");
        let listener = UnixListener::bind(&socket).expect("bind fake daemon socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking fake daemon listener");
        let subscribe_since = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_since = Arc::clone(&subscribe_since);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            while !accept_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let since = Arc::clone(&accept_since);
                        thread::spawn(move || handle_connection(stream, since));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            _dir: dir,
            socket,
            subscribe_since,
            stop,
            accept_thread: Some(accept_thread),
        }
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn session_summary(state: &str) -> Value {
    json!({
        "id": "s-1",
        "project_path": "/tmp/project",
        "title": "Resync session",
        "preset": null,
        "model": "fake/model",
        "thinking": "high",
        "state": state,
        "pi_session_id": "s-1",
        "pi_session_file": "/tmp/pi-sessions/s-1.jsonl",
        "created_at": 1765000000,
        "updated_at": 1765000100,
        "ended_at": null,
        "last_error": null
    })
}

fn send_response(stream: &mut UnixStream, id: &str, result: Value) {
    let line = json!({"id": id, "result": result}).to_string();
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

fn send_event(stream: &mut UnixStream, seq: u64, text: &str) {
    let event = json!({
        "event": "session.message",
        "data": {
            "session_id": "s-1",
            "message": {"role": "assistant", "content": text}
        },
        "seq": seq
    });
    let _ = stream.write_all(event.to_string().as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

fn handle_connection(mut stream: UnixStream, subscribe_since: Arc<Mutex<Vec<Option<u64>>>>) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        let id = request
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = request.get("params").cloned().unwrap_or(json!({}));
        match method {
            "hello" => send_response(
                &mut stream,
                &id,
                json!({"protocol": 1, "daemon_version": "test"}),
            ),
            "sessions.list" => send_response(&mut stream, &id, json!([session_summary("idle")])),
            "state.snapshot" => send_response(
                &mut stream,
                &id,
                json!({
                    "projects": [],
                    "sessions": [session_summary("running")],
                    "seq": 2,
                    "daemon_version": "test",
                    "protocol": 1
                }),
            ),
            "events.subscribe" => {
                let since = params.get("since").and_then(Value::as_u64);
                subscribe_since
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(since);
                send_response(&mut stream, &id, json!({}));
                match since {
                    None => {
                        // seq 1 is applied; seq 3 skips seq 2 and forces a resync.
                        send_event(&mut stream, 1, "Hello");
                        send_event(&mut stream, 3, "World");
                    }
                    Some(2) => {
                        // Resubscribed at the snapshot seq: replay only seq 3.
                        send_event(&mut stream, 3, "World");
                    }
                    Some(_) => {}
                }
            }
            _ => send_response(&mut stream, &id, json!({})),
        }
    }
}

fn pump_until(app: &mut App, timeout: Duration, mut done: impl FnMut(&App) -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = app.update(Message::Tick);
        if done(app) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn resync_resubscribes_from_snapshot_seq_without_duplicate_messages() {
    let mut daemon = FakeDaemon::start();
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.session_tabs().tabs().iter().any(|tab| tab.id == "s-1"),
        "initial sessions.list did not open the tab: {:?}",
        app.session_tabs().tabs()
    );

    let done = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_chat("s-1").is_some_and(|chat| {
            chat.messages()
                .iter()
                .any(|message| message.text == "World")
        })
    });
    assert!(
        done,
        "resync did not deliver the post-gap event; status={:?}, messages={:?}",
        app.status(),
        app.session_chat("s-1").map(|chat| chat.messages().to_vec())
    );

    let messages = app
        .session_chat("s-1")
        .expect("chat for s-1")
        .messages()
        .to_vec();
    let texts: Vec<&str> = messages
        .iter()
        .map(|message| message.text.as_str())
        .collect();
    assert_eq!(texts, vec!["Hello", "World"], "messages = {messages:?}");

    assert!(
        app.status().is_none(),
        "resync must not report the daemon as unavailable: {:?}",
        app.status()
    );
    assert!(
        app.status()
            .is_none_or(|status| !status.contains(i18n::DAEMON_UNAVAILABLE)),
        "false daemon-unavailable status: {:?}",
        app.status()
    );

    let since = daemon
        .subscribe_since
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(since.contains(&None), "initial subscribe = {since:?}");
    assert!(
        since.contains(&Some(2)),
        "resubscribe must pass the snapshot seq: {since:?}"
    );

    let tab = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == "s-1")
        .expect("s-1 tab");
    assert_eq!(tab.state, SessionState::Running);
    assert!(app.session_chat("s-1").expect("chat for s-1").can_stop());

    drop(app);
    daemon.shutdown();
}
