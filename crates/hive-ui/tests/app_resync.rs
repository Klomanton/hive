//! Connect/reconnect and seq-gap resync flow: snapshot refresh and resubscribe with `since`
//! (spec §6).

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_ui::app::{App, Message};
use hive_ui::i18n;
use serde_json::{json, Value};
use tempfile::TempDir;

struct FakeState {
    snapshot_seqs: Vec<u64>,
    snapshot_calls: usize,
    messages: Vec<Value>,
    message_batches: Vec<Vec<Value>>,
    message_calls: usize,
    ring: Vec<Value>,
}

impl FakeState {
    fn new(snapshot_seqs: Vec<u64>, messages: Vec<Value>, ring: Vec<Value>) -> Self {
        Self {
            snapshot_seqs,
            snapshot_calls: 0,
            messages,
            message_batches: Vec::new(),
            message_calls: 0,
            ring,
        }
    }

    fn next_snapshot_seq(&mut self) -> u64 {
        let index = self
            .snapshot_calls
            .min(self.snapshot_seqs.len().saturating_sub(1));
        self.snapshot_calls += 1;
        self.snapshot_seqs[index]
    }

    fn next_messages(&mut self) -> Vec<Value> {
        if self.message_batches.is_empty() {
            return self.messages.clone();
        }
        let index = self
            .message_calls
            .min(self.message_batches.len().saturating_sub(1));
        self.message_calls += 1;
        self.message_batches[index].clone()
    }
}

struct FakeDaemon {
    _dir: TempDir,
    socket: PathBuf,
    state: Arc<Mutex<FakeState>>,
    subscribe_since: Arc<Mutex<Vec<Option<u64>>>>,
    subscriptions: Arc<Mutex<Vec<UnixStream>>>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl FakeDaemon {
    fn start(state: FakeState) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("hived.sock");
        let listener = UnixListener::bind(&socket).expect("bind fake daemon socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking fake daemon listener");
        let state = Arc::new(Mutex::new(state));
        let subscribe_since = Arc::new(Mutex::new(Vec::new()));
        let subscriptions = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_state = Arc::clone(&state);
        let accept_since = Arc::clone(&subscribe_since);
        let accept_subscriptions = Arc::clone(&subscriptions);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            while !accept_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = Arc::clone(&accept_state);
                        let since = Arc::clone(&accept_since);
                        let subscriptions = Arc::clone(&accept_subscriptions);
                        thread::spawn(move || {
                            handle_connection(stream, state, since, subscriptions)
                        });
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
            state,
            subscribe_since,
            subscriptions,
            stop,
            accept_thread: Some(accept_thread),
        }
    }

    fn update(&self, update: impl FnOnce(&mut FakeState)) {
        update(&mut lock(&self.state));
    }

    fn drop_subscriptions(&self) {
        let streams: Vec<UnixStream> = std::mem::take(&mut *lock(&self.subscriptions));
        for stream in streams {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn subscribe_since(&self) -> Vec<Option<u64>> {
        lock(&self.subscribe_since).clone()
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.drop_subscriptions();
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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

fn message(role: &str, text: &str) -> Value {
    json!({"role": role, "content": text})
}

fn timestamped_message(role: &str, text: &str, timestamp: u64) -> Value {
    json!({"role": role, "content": text, "timestamp": timestamp})
}

fn message_event(seq: u64, role: &str, text: &str) -> Value {
    message_event_with(seq, message(role, text))
}

fn message_event_with(seq: u64, message: Value) -> Value {
    json!({
        "event": "session.message",
        "data": {
            "session_id": "s-1",
            "message": message
        },
        "seq": seq
    })
}

fn send_response(stream: &mut UnixStream, id: &str, result: Value) {
    let line = json!({"id": id, "result": result}).to_string();
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

fn send_event(stream: &mut UnixStream, event: &Value) {
    let _ = stream.write_all(event.to_string().as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

fn handle_connection(
    mut stream: UnixStream,
    state: Arc<Mutex<FakeState>>,
    subscribe_since: Arc<Mutex<Vec<Option<u64>>>>,
    subscriptions: Arc<Mutex<Vec<UnixStream>>>,
) {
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
            "sessions.messages" => {
                let messages = lock(&state).next_messages();
                send_response(&mut stream, &id, json!({"messages": messages}));
            }
            "state.snapshot" => {
                let seq = lock(&state).next_snapshot_seq();
                send_response(
                    &mut stream,
                    &id,
                    json!({
                        "projects": [],
                        "sessions": [session_summary("running")],
                        "seq": seq,
                        "daemon_version": "test",
                        "protocol": 1
                    }),
                );
            }
            "events.subscribe" => {
                let since = params.get("since").and_then(Value::as_u64);
                lock(&subscribe_since).push(since);
                send_response(&mut stream, &id, json!({}));
                if let Ok(clone) = stream.try_clone() {
                    lock(&subscriptions).push(clone);
                }
                let replay: Vec<Value> = lock(&state)
                    .ring
                    .iter()
                    .filter(|event| match since {
                        None => true,
                        Some(seq) => event
                            .get("seq")
                            .and_then(Value::as_u64)
                            .is_some_and(|event_seq| event_seq > seq),
                    })
                    .cloned()
                    .collect();
                for event in replay {
                    send_event(&mut stream, &event);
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

fn settle(app: &mut App, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        let _ = app.update(Message::Tick);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn chat_texts(app: &App) -> Vec<&str> {
    app.session_chat("s-1")
        .map(|chat| {
            chat.messages()
                .iter()
                .map(|message| message.text.as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn resync_resubscribes_from_snapshot_seq_without_duplicate_messages() {
    let daemon = FakeDaemon::start(FakeState::new(
        vec![2, 4],
        Vec::new(),
        vec![
            message_event(3, "assistant", "Hello"),
            message_event(5, "assistant", "World"),
        ],
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.session_tabs().tabs().iter().any(|tab| tab.id == "s-1"),
        "initial snapshot did not open the tab: {:?}",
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

    let texts = chat_texts(&app);
    assert_eq!(texts, vec!["Hello", "World"], "texts = {texts:?}");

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

    let since = daemon.subscribe_since();
    assert_eq!(
        since,
        vec![Some(2), Some(4)],
        "subscriptions must pass explicit snapshot seqs: {since:?}"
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
    let mut daemon = daemon;
    daemon.shutdown();
}

#[test]
fn reconnect_reloads_messages_and_subscribes_after_snapshot_seq() {
    let mut daemon = FakeDaemon::start(FakeState::new(
        vec![2],
        vec![message("user", "Hello"), message("assistant", "Hi")],
        vec![
            message_event(1, "user", "Hello"),
            message_event(2, "assistant", "Hi"),
        ],
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let initial = pump_until(&mut app, Duration::from_secs(2), |app| {
        chat_texts(app) == vec!["Hello", "Hi"]
    });
    assert!(initial, "initial messages missing: {:?}", chat_texts(&app));
    settle(&mut app, Duration::from_millis(150));
    assert_eq!(
        chat_texts(&app),
        vec!["Hello", "Hi"],
        "ring replay must not duplicate loaded history"
    );
    assert_eq!(daemon.subscribe_since(), vec![Some(2)]);

    daemon.drop_subscriptions();
    let closed = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.status()
            .is_some_and(|status| status.contains(i18n::DAEMON_UNAVAILABLE))
    });
    assert!(
        closed,
        "connection loss was not reported; status={:?}",
        app.status()
    );

    daemon.update(|state| {
        state.snapshot_seqs = vec![3];
        state.messages.push(message("assistant", "While away"));
        state.ring.push(message_event(3, "assistant", "While away"));
    });

    let reconnected = pump_until(&mut app, Duration::from_secs(4), |app| {
        chat_texts(app) == vec!["Hello", "Hi", "While away"]
    });
    assert!(
        reconnected,
        "reconnect did not refresh messages exactly once; status={:?}, messages={:?}",
        app.status(),
        chat_texts(&app)
    );
    settle(&mut app, Duration::from_millis(150));
    assert_eq!(
        chat_texts(&app),
        vec!["Hello", "Hi", "While away"],
        "reconnect must keep exactly one copy of each message"
    );
    assert!(
        app.status().is_none(),
        "unexpected status after reconnect: {:?}",
        app.status()
    );

    let since = daemon.subscribe_since();
    assert_eq!(
        since,
        vec![Some(2), Some(3)],
        "reconnect must subscribe with since = Some(snapshot seq): {since:?}"
    );
    assert!(
        since.iter().all(Option::is_some),
        "subscriptions must never start from since=None: {since:?}"
    );

    drop(app);
    daemon.shutdown();
}

#[test]
fn reconnect_preserves_chat_when_sessions_messages_is_empty() {
    let mut daemon = FakeDaemon::start(FakeState::new(
        vec![1, 2],
        vec![message("user", "Hello"), message("assistant", "Hi")],
        Vec::new(),
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let initial = pump_until(&mut app, Duration::from_secs(2), |app| {
        chat_texts(app) == vec!["Hello", "Hi"]
    });
    assert!(initial, "initial history missing: {:?}", chat_texts(&app));
    assert_eq!(daemon.subscribe_since(), vec![Some(1)]);

    daemon.drop_subscriptions();
    let closed = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.status()
            .is_some_and(|status| status.contains(i18n::DAEMON_UNAVAILABLE))
    });
    assert!(closed, "connection loss was not reported");

    // A finished/closed session has no live pi process, so the daemon returns no messages.
    daemon.update(|state| {
        state.snapshot_seqs = vec![2];
        state.messages = Vec::new();
    });

    let reconnected = pump_until(&mut app, Duration::from_secs(4), |app| {
        app.status().is_none() && daemon.subscribe_since().len() >= 2
    });
    assert!(
        reconnected,
        "reconnect did not complete; status={:?}",
        app.status()
    );
    settle(&mut app, Duration::from_millis(150));
    assert_eq!(
        chat_texts(&app),
        vec!["Hello", "Hi"],
        "empty sessions.messages must not wipe displayed chat on reconnect"
    );
    assert_eq!(daemon.subscribe_since(), vec![Some(1), Some(2)]);

    drop(app);
    daemon.shutdown();
}

#[test]
fn replayed_message_also_present_in_fetched_history_is_not_duplicated() {
    let echoed = timestamped_message("assistant", "Echo", 1_700_000_000_000);
    let mut daemon = FakeDaemon::start(FakeState::new(
        vec![2],
        vec![echoed.clone()],
        vec![message_event_with(3, echoed)],
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);

    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        chat_texts(app) == vec!["Echo"]
    });
    assert!(loaded, "fetched history missing: {:?}", chat_texts(&app));
    settle(&mut app, Duration::from_millis(200));
    assert_eq!(daemon.subscribe_since(), vec![Some(2)]);
    assert_eq!(
        chat_texts(&app),
        vec!["Echo"],
        "event with seq > snapshot seq also present in fetched history must commit once"
    );

    drop(app);
    daemon.shutdown();
}

#[test]
fn resync_reloads_history_messages_dropped_from_the_ring() {
    let before = message("assistant", "Before gap");
    let recovered = message("assistant", "Recovered");
    let after = message("assistant", "After gap");
    let mut state = FakeState::new(
        vec![2, 4],
        Vec::new(),
        vec![
            message_event_with(3, before.clone()),
            message_event_with(5, after),
        ],
    );
    state.message_batches = vec![vec![before.clone()], vec![before, recovered]];
    let mut daemon = FakeDaemon::start(state);
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);

    let done = pump_until(&mut app, Duration::from_secs(3), |app| {
        chat_texts(app) == vec!["Before gap", "Recovered", "After gap"]
    });
    assert!(
        done,
        "resync did not reload history dropped from the ring; status={:?}, messages={:?}",
        app.status(),
        chat_texts(&app)
    );
    assert_eq!(daemon.subscribe_since(), vec![Some(2), Some(4)]);

    drop(app);
    daemon.shutdown();
}
