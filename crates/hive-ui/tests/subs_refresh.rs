//! Background subscriptions loading/refresh tests (T14 review fixes, spec §10).

use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_testkit::SandboxEnv;
use hive_ui::app::{App, AppPage, Message};
use hive_ui::subs::SubsState;
use iced::advanced::widget::Tree;
use serde_json::{json, Value};
use tempfile::TempDir;

const ACTIVE_PROVIDER: &str = "opencode-go";
const ACTIVE_MODEL: &str = "deepseek-v4.1-flash";

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn ready_status(provider: &str, model: &str) -> Value {
    json!({
        "active": {"provider": provider, "model": model},
        "fallback": null,
        "checked_at": 1_764_999_000,
        "providers": [
            {"provider": provider, "readiness": "ready", "reason": null}
        ]
    })
}

struct FakeState {
    results: Vec<Value>,
    calls: Vec<Value>,
}

struct FakeDaemon {
    _dir: TempDir,
    socket: PathBuf,
    state: Arc<Mutex<FakeState>>,
    streams: Arc<Mutex<Vec<UnixStream>>>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl FakeDaemon {
    fn start(delay: Duration, results: Vec<Value>) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("hived.sock");
        let listener = UnixListener::bind(&socket).expect("bind fake daemon socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking fake daemon listener");
        let state = Arc::new(Mutex::new(FakeState {
            results,
            calls: Vec::new(),
        }));
        let streams = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_state = Arc::clone(&state);
        let accept_streams = Arc::clone(&streams);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            while !accept_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Ok(clone) = stream.try_clone() {
                            lock(&accept_streams).push(clone);
                        }
                        let state = Arc::clone(&accept_state);
                        thread::spawn(move || handle_connection(stream, state, delay));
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
            streams,
            stop,
            accept_thread: Some(accept_thread),
        }
    }

    fn calls(&self) -> Vec<Value> {
        lock(&self.state).calls.clone()
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let streams: Vec<UnixStream> = std::mem::take(&mut *lock(&self.streams));
        for stream in streams {
            let _ = stream.shutdown(Shutdown::Both);
        }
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

fn send_response(stream: &mut UnixStream, id: &str, result: Value) {
    let line = json!({ "id": id, "result": result }).to_string();
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
}

fn handle_connection(mut stream: UnixStream, state: Arc<Mutex<FakeState>>, delay: Duration) {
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
            "state.snapshot" => send_response(
                &mut stream,
                &id,
                json!({
                    "projects": [],
                    "sessions": [],
                    "seq": 0,
                    "daemon_version": "test",
                    "protocol": 1
                }),
            ),
            "subs.status" => {
                let result = {
                    let mut state = lock(&state);
                    let index = state.calls.len();
                    state.calls.push(params);
                    let last = state.results.len().saturating_sub(1);
                    state.results[index.min(last)].clone()
                };
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
                send_response(&mut stream, &id, result);
            }
            "events.subscribe" => send_response(&mut stream, &id, json!({})),
            _ => send_response(&mut stream, &id, json!({})),
        }
    }
}

fn config_without_projects() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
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
        thread::sleep(Duration::from_millis(10));
    }
}

fn shutdown_app_and_daemon(app: App, mut daemon: FakeDaemon) {
    drop(app);
    daemon.shutdown();
}

/// Opening the page requests cached status (`refresh: false`) on a background thread, so the
/// UI update returns immediately even while the daemon is slow.
#[test]
fn open_subs_uses_cached_status_without_blocking_event_loop() {
    let _env = SandboxEnv::new();
    let delay = Duration::from_millis(400);
    let daemon = FakeDaemon::start(delay, vec![ready_status(ACTIVE_PROVIDER, ACTIVE_MODEL)]);
    let mut app = App::with_socket(daemon.socket.clone(), config_without_projects());

    let started = Instant::now();
    let _ = app.update(Message::OpenSubs);
    assert!(
        started.elapsed() < Duration::from_millis(150),
        "OpenSubs blocked the event loop for {:?}",
        started.elapsed()
    );
    assert_eq!(app.page(), AppPage::Subs);
    assert!(app.subs_refreshing());
    assert_eq!(app.subs_view().state, SubsState::Unknown);

    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing() && app.subs_view().state == SubsState::Loaded
    });
    assert!(
        loaded,
        "subs.status did not arrive; status={:?}",
        app.status()
    );
    assert_eq!(daemon.calls(), vec![json!({"refresh": false})]);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    shutdown_app_and_daemon(app, daemon);
}

/// The explicit Refresh action forces `refresh: true` on a background thread and updates the
/// view when the tick drains the result.
#[test]
fn refresh_subs_runs_forced_check_in_background_and_updates_view() {
    let _env = SandboxEnv::new();
    let delay = Duration::from_millis(300);
    let daemon = FakeDaemon::start(
        delay,
        vec![
            ready_status(ACTIVE_PROVIDER, ACTIVE_MODEL),
            ready_status("qwen", "new-model"),
        ],
    );
    let mut app = App::with_socket(daemon.socket.clone(), config_without_projects());
    let _ = app.update(Message::OpenSubs);
    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing() && app.subs_view().state == SubsState::Loaded
    });
    assert!(loaded, "initial subs.status did not arrive");
    assert_eq!(daemon.calls(), vec![json!({"refresh": false})]);

    let started = Instant::now();
    let _ = app.update(Message::RefreshSubs);
    assert!(
        started.elapsed() < Duration::from_millis(150),
        "RefreshSubs blocked the event loop for {:?}",
        started.elapsed()
    );
    assert!(app.subs_refreshing());
    assert_eq!(
        app.subs_view().active_label().as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );

    let refreshed = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing()
            && app
                .subs_view()
                .active_label()
                .is_some_and(|label| label.contains("qwen"))
    });
    assert!(
        refreshed,
        "refreshed status did not arrive; status={:?}",
        app.status()
    );
    assert_eq!(
        daemon.calls(),
        vec![json!({"refresh": false}), json!({"refresh": true})]
    );
    assert_eq!(
        app.subs_view().active_label().as_deref(),
        Some("qwen · new-model")
    );

    shutdown_app_and_daemon(app, daemon);
}

/// A malformed refresh response becomes a readable one-line status without panicking, and the
/// app keeps rendering.
#[test]
fn refresh_subs_error_shows_readable_status_without_panic() {
    let _env = SandboxEnv::new();
    let daemon = FakeDaemon::start(
        Duration::ZERO,
        vec![
            ready_status(ACTIVE_PROVIDER, ACTIVE_MODEL),
            json!({"active": "not-an-object"}),
        ],
    );
    let mut app = App::with_socket(daemon.socket.clone(), config_without_projects());
    let _ = app.update(Message::OpenSubs);
    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing() && app.subs_view().state == SubsState::Loaded
    });
    assert!(loaded, "initial subs.status did not arrive");

    let _ = app.update(Message::RefreshSubs);
    let finished = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing()
    });
    assert!(finished, "failed refresh did not finish");
    let status = app.status().expect("readable error status line");
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(
        status.contains(hive_ui::i18n::request_failed()),
        "unexpected status: {status:?}"
    );
    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    shutdown_app_and_daemon(app, daemon);
}
