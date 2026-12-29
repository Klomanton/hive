//! Connect/reconnect and seq-gap resync flow with console re-attachment via `sessions.terminal`.

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::{Config, SessionState};
use hive_ipc::encode_bytes;
use hive_testkit::SandboxEnv;
use hive_ui::app::{App, Message};
use hive_ui::i18n;
use hive_ui::ui_state::{self, UiState, UI_STATE_FILE};
use serde_json::{json, Value};
use tempfile::TempDir;

struct FakeState {
    snapshot_seqs: Vec<u64>,
    snapshot_calls: usize,
    snapshot_orders: Vec<Vec<String>>,
    snapshot_state: String,
    ring: Vec<Value>,
    terminal_responses: Vec<Value>,
    terminal_calls: usize,
    ephemeral: Vec<Value>,
}

impl FakeState {
    fn new(snapshot_seqs: Vec<u64>, terminal_responses: Vec<Value>, ring: Vec<Value>) -> Self {
        Self {
            snapshot_seqs,
            snapshot_calls: 0,
            snapshot_orders: vec![vec!["s-1".to_owned()]],
            snapshot_state: "running".to_owned(),
            ring,
            terminal_responses,
            terminal_calls: 0,
            ephemeral: Vec::new(),
        }
    }

    fn next_snapshot_seq(&mut self) -> u64 {
        let index = self
            .snapshot_calls
            .min(self.snapshot_seqs.len().saturating_sub(1));
        self.snapshot_calls += 1;
        self.snapshot_seqs[index]
    }

    fn next_terminal(&mut self) -> Value {
        let index = self
            .terminal_calls
            .min(self.terminal_responses.len().saturating_sub(1));
        self.terminal_calls += 1;
        self.terminal_responses
            .get(index)
            .cloned()
            .unwrap_or_else(|| terminal_response(0, true, 80, 24, ""))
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

    fn terminal_calls(&self) -> usize {
        lock(&self.state).terminal_calls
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

fn session_summary_with_id(id: &str, state: &str) -> Value {
    json!({
        "id": id,
        "project_path": "/tmp/project",
        "title": "Resync session",
        "preset": null,
        "model": "fake/model",
        "thinking": "high",
        "state": state,
        "pi_session_id": id,
        "pi_session_file": format!("/tmp/pi-sessions/{id}.jsonl"),
        "created_at": 1765000000,
        "updated_at": 1765000100,
        "ended_at": null,
        "last_error": null
    })
}

fn session_summary(state: &str) -> Value {
    session_summary_with_id("s-1", state)
}

fn terminal_response(seq: u64, alive: bool, cols: u16, rows: u16, text: &str) -> Value {
    json!({
        "session_id": "s-1",
        "state": "running",
        "alive": alive,
        "cols": cols,
        "rows": rows,
        "seq": seq,
        "data": encode_bytes(text.as_bytes())
    })
}

fn state_event(seq: u64, state: &str) -> Value {
    json!({
        "event": "session.state",
        "data": {"session_id": "s-1", "state": state},
        "seq": seq
    })
}

fn output_event(seq: u64, text: &str) -> Value {
    json!({
        "event": "session.output",
        "data": {
            "session_id": "s-1",
            "seq": seq,
            "data": encode_bytes(text.as_bytes())
        }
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
            "sessions.terminal" => {
                let response = lock(&state).next_terminal();
                send_response(&mut stream, &id, response);
            }
            "state.snapshot" => {
                let (seq, snapshot_state, order) = {
                    let mut state = lock(&state);
                    let index = state.snapshot_calls;
                    let seq = state.next_snapshot_seq();
                    let order = state
                        .snapshot_orders
                        .get(index)
                        .or_else(|| state.snapshot_orders.last())
                        .cloned()
                        .unwrap_or_else(|| vec!["s-1".to_owned()]);
                    (seq, state.snapshot_state.clone(), order)
                };
                let sessions: Vec<Value> = order
                    .iter()
                    .map(|id| session_summary_with_id(id, &snapshot_state))
                    .collect();
                send_response(
                    &mut stream,
                    &id,
                    json!({
                        "projects": [],
                        "sessions": sessions,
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
                let (replay, ephemeral): (Vec<Value>, Vec<Value>) = {
                    let state = lock(&state);
                    let replay = state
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
                    (replay, state.ephemeral.clone())
                };
                for event in replay {
                    send_event(&mut stream, &event);
                }
                for event in ephemeral {
                    send_event(&mut stream, &event);
                }
            }
            _ => send_response(&mut stream, &id, json!({})),
        }
    }
}

fn tab_ids(app: &App) -> Vec<String> {
    app.session_tabs()
        .tabs()
        .iter()
        .map(|tab| tab.id.clone())
        .collect()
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
fn initial_connect_attaches_active_console_and_feeds_output_events() {
    let _env = SandboxEnv::new();
    let mut state = FakeState::new(
        vec![2],
        vec![terminal_response(
            2,
            true,
            80,
            24,
            "\x1b[32mREADY\x1b[0m\r\n",
        )],
        Vec::new(),
    );
    state.ephemeral = vec![output_event(3, "line-two\r\n")];
    let mut daemon = FakeDaemon::start(state);
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.session_tabs().tabs().iter().any(|tab| tab.id == "s-1"),
        "initial snapshot did not open the tab: {:?}",
        app.session_tabs().tabs()
    );

    let ready = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_console("s-1")
            .is_some_and(|console| console.screen_text().contains("READY"))
    });
    assert!(
        ready,
        "replay snapshot was not attached; status={:?}, console={:?}",
        app.status(),
        app.session_console("s-1")
    );
    let fed = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_console("s-1")
            .is_some_and(|console| console.screen_text().contains("line-two"))
    });
    assert!(
        fed,
        "session.output event did not feed the parser; status={:?}, screen={:?}",
        app.status(),
        app.session_console("s-1")
            .map(|console| console.screen_text())
    );
    let console = app.session_console("s-1").expect("console");
    assert!(console.attached);
    assert!(console.alive);
    assert_eq!(console.last_seq, 3);
    assert_eq!(daemon.subscribe_since(), vec![Some(2)]);
    assert_eq!(daemon.terminal_calls(), 1);
    assert!(app.status().is_none());
    let tab = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == "s-1")
        .expect("s-1 tab");
    assert_eq!(tab.state, SessionState::Running);

    drop(app);
    daemon.shutdown();
}

#[test]
fn idle_snapshot_opens_tab_and_requires_close_confirmation() {
    let _env = SandboxEnv::new();
    let mut state = FakeState::new(
        vec![1],
        vec![terminal_response(1, true, 80, 24, "IDLE\r\n")],
        Vec::new(),
    );
    state.snapshot_state = "idle".to_owned();
    let mut daemon = FakeDaemon::start(state);
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let tab = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| tab.id == "s-1")
        .expect("idle snapshot must open a session tab");
    assert_eq!(tab.state, SessionState::Idle);

    let _ = app.update(Message::RequestCloseTab("s-1".to_owned()));
    assert!(
        app.session_tabs().tabs().iter().any(|tab| tab.id == "s-1"),
        "closing an idle live session must wait for confirmation"
    );
    let _ = app.update(Message::ConfirmCloseTab);
    assert!(
        app.session_tabs().tabs().iter().all(|tab| tab.id != "s-1"),
        "confirmed close must remove the idle session tab"
    );

    drop(app);
    daemon.shutdown();
}

#[test]
fn resync_resubscribes_from_snapshot_seq_and_reattaches_console() {
    let _env = SandboxEnv::new();
    let daemon = FakeDaemon::start(FakeState::new(
        vec![2, 4],
        vec![
            terminal_response(2, true, 80, 24, "\x1b[32mFIRST\x1b[0m\r\n"),
            terminal_response(5, true, 80, 24, "\x1b[32mRECOVERED\x1b[0m\r\n"),
        ],
        vec![
            state_event(3, "running"),
            // Missing seq 4 forces the client to refetch the snapshot and resubscribe.
            state_event(5, "running"),
        ],
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let recovered = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_console("s-1")
            .is_some_and(|console| console.screen_text().contains("RECOVERED"))
    });
    assert!(
        recovered,
        "resync did not re-attach the console replay; status={:?}, screen={:?}",
        app.status(),
        app.session_console("s-1")
            .map(|console| console.screen_text())
    );
    assert!(
        app.status().is_none(),
        "resync must not report the daemon as unavailable: {:?}",
        app.status()
    );
    assert_eq!(
        daemon.subscribe_since(),
        vec![Some(2), Some(4)],
        "subscriptions must pass explicit snapshot seqs"
    );
    assert_eq!(
        daemon.terminal_calls(),
        2,
        "resync must refetch the console"
    );
    assert!(app.session_console("s-1").is_some_and(|c| c.attached));

    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}

#[test]
fn reconnect_reattaches_console_and_subscribes_after_snapshot_seq() {
    let _env = SandboxEnv::new();
    let mut daemon = FakeDaemon::start(FakeState::new(
        vec![1, 2],
        vec![
            terminal_response(1, true, 80, 24, "\x1b[32mOLD\x1b[0m\r\n"),
            terminal_response(3, true, 80, 24, "\x1b[32mNEW\x1b[0m\r\n"),
        ],
        Vec::new(),
    ));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );
    let initial = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.session_console("s-1")
            .is_some_and(|console| console.screen_text().contains("OLD"))
    });
    assert!(initial, "initial console replay missing");
    assert_eq!(daemon.subscribe_since(), vec![Some(1)]);

    daemon.drop_subscriptions();
    let closed = pump_until(&mut app, Duration::from_secs(2), |app| {
        app.status()
            .is_some_and(|status| status.contains(i18n::daemon_unavailable()))
    });
    assert!(
        closed,
        "connection loss was not reported; status={:?}",
        app.status()
    );
    assert!(
        app.session_console("s-1")
            .is_some_and(|console| !console.attached),
        "console must detach when the connection is lost"
    );

    daemon.update(|state| {
        state.snapshot_seqs = vec![2];
        state.ephemeral = vec![output_event(4, "LIVE\r\n")];
    });

    let reconnected = pump_until(&mut app, Duration::from_secs(4), |app| {
        app.session_console("s-1").is_some_and(|console| {
            console.attached
                && console.screen_text().contains("NEW")
                && console.screen_text().contains("LIVE")
        })
    });
    assert!(
        reconnected,
        "reconnect did not reattach the console; status={:?}, screen={:?}",
        app.status(),
        app.session_console("s-1")
            .map(|console| console.screen_text())
    );
    assert!(
        app.status().is_none(),
        "unexpected status after reconnect: {:?}",
        app.status()
    );
    let since = daemon.subscribe_since();
    assert_eq!(
        since,
        vec![Some(1), Some(2)],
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
fn resync_preserves_saved_tab_order_and_active_over_snapshot_order() {
    let env = SandboxEnv::new();
    let mut state = FakeState::new(
        vec![2, 4],
        vec![
            terminal_response(2, true, 80, 24, "FIRST\r\n"),
            terminal_response(5, true, 80, 24, "RECOVERED\r\n"),
        ],
        vec![
            state_event(3, "running"),
            // Missing seq 4 forces the client to refetch the snapshot and resubscribe.
            state_event(5, "running"),
        ],
    );
    state.snapshot_orders = vec![
        vec!["s-1".to_owned(), "s-2".to_owned(), "s-3".to_owned()],
        vec!["s-3".to_owned(), "s-2".to_owned(), "s-1".to_owned()],
    ];
    let mut daemon = FakeDaemon::start(state);
    let state_path = env.state_dir().join(UI_STATE_FILE);
    ui_state::save(
        &state_path,
        &UiState {
            tabs: vec!["s-2".to_owned(), "s-3".to_owned(), "s-1".to_owned()],
            active: Some("s-2".to_owned()),
        },
    );
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let saved_order = vec!["s-2".to_owned(), "s-3".to_owned(), "s-1".to_owned()];
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );
    assert_eq!(tab_ids(&app), saved_order);
    assert_eq!(app.session_tabs().active(), Some("s-2"));

    let resynced = pump_until(&mut app, Duration::from_secs(3), |app| {
        app.session_console("s-2")
            .is_some_and(|console| console.screen_text().contains("RECOVERED"))
    });
    assert!(
        resynced,
        "seq-gap resync did not complete; status={:?}, screen={:?}",
        app.status(),
        app.session_console("s-2")
            .map(|console| console.screen_text())
    );
    assert_eq!(
        daemon.subscribe_since(),
        vec![Some(2), Some(4)],
        "resync must refetch the snapshot after the seq gap"
    );
    assert_eq!(
        tab_ids(&app),
        saved_order,
        "resync snapshot order must not reorder saved tabs"
    );
    assert_eq!(
        app.session_tabs().active(),
        Some("s-2"),
        "resync must preserve the saved active tab"
    );
    let persisted = ui_state::load(&state_path).expect("persisted ui-state.json");
    assert_eq!(
        persisted.tabs, saved_order,
        "saved ui-state.json must not be rewritten to snapshot order"
    );
    assert_eq!(persisted.active.as_deref(), Some("s-2"));

    drop(app);
    daemon.shutdown();
}
