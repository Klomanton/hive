//! Subscriptions page rendering and app integration tests (T14, spec §10, UC-10).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::subs::{ProviderStatus, QuotaLog, Readiness, SubsStatus, Subscription};
use hive_core::Config;
use hive_testkit::{subs_fixture, SandboxEnv};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::subs::{SubsState, SubsView};
use hive_ui::views::subs as subs_view;
use iced::advanced::widget::Tree;
use serde_json::{json, Value};
use tempfile::TempDir;

const ACTIVE_PROVIDER: &str = "opencode-go";
const ACTIVE_MODEL: &str = "deepseek-v4.1-flash";

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn sub(provider: &str, model: &str) -> Subscription {
    Subscription {
        provider: provider.to_owned(),
        model: model.to_owned(),
    }
}

fn provider_status(provider: &str, readiness: Readiness, reason: Option<&str>) -> ProviderStatus {
    ProviderStatus {
        provider: provider.to_owned(),
        readiness,
        reason: reason.map(str::to_owned),
    }
}

fn ready_status() -> SubsStatus {
    SubsStatus {
        active: Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)),
        fallback: Some(sub("qwen", "deepseek-v4.1-flash-1017")),
        checked_at: 1_764_999_000,
        readiness: vec![
            provider_status(ACTIVE_PROVIDER, Readiness::Ready, None),
            provider_status("qwen", Readiness::NotReady, Some("expired")),
        ],
    }
}

fn render_nodes(view: &SubsView) -> usize {
    let element = subs_view::view(view);
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

/// T14: Ready, red-badge and Unknown views render headlessly with distinct node counts.
#[test]
fn subs_page_renders_ready_red_and_unknown_views() {
    let ready = SubsView::from_status(&ready_status(), &QuotaLog::default(), 1_765_000_000);
    assert_eq!(ready.state, SubsState::Loaded);
    assert!(!ready.active_badge_red);
    assert_eq!(
        ready.active_label().as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );
    let ready_nodes = render_nodes(&ready);
    assert!(ready_nodes > 0);

    let mut red_status = ready_status();
    red_status.readiness = vec![
        provider_status(ACTIVE_PROVIDER, Readiness::NotReady, Some("expired")),
        provider_status("qwen", Readiness::Ready, None),
    ];
    let red = SubsView::from_status(&red_status, &QuotaLog::default(), 1_765_000_000);
    assert!(red.active_badge_red);
    let red_nodes = render_nodes(&red);
    assert!(red_nodes > 0);
    assert_ne!(
        red_nodes, ready_nodes,
        "red active badge must be distinguishable in the rendered tree"
    );

    let unknown =
        SubsView::from_status(&SubsStatus::default(), &QuotaLog::default(), 1_765_000_000);
    assert_eq!(unknown.state, SubsState::Unknown);
    assert_eq!(unknown.active_label(), None);
    let unknown_nodes = render_nodes(&unknown);
    assert!(unknown_nodes > 0);
    assert_ne!(
        unknown_nodes, ready_nodes,
        "unknown state must render differently from loaded state"
    );
}

fn copy_subs_fixtures(dir: &Path) {
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), dir.join(name)).expect("copy subs fixture");
    }
}

fn config_with_agent_dir(agent_dir: &Path) -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config.pi.agent_dir = agent_dir.display().to_string();
    config
}

/// T14 acceptance: local mode reads a temp pi agent dir with the subs fixtures.
#[test]
fn local_mode_loads_fixtures_from_configured_agent_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(dir.path());

    let mut app = App::local(config_with_agent_dir(dir.path()));
    let _ = app.update(Message::OpenSubs);
    assert_eq!(app.page(), AppPage::Subs);

    let view = app.subs_view();
    assert_eq!(view.state, SubsState::Loaded);
    assert_eq!(view.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(
        view.fallback,
        Some(sub(
            "qwen-token-plan-individual",
            "deepseek-v4.1-flash-1017"
        ))
    );
    assert_eq!(view.checked_at, 1_764_999_000);
    assert_eq!(
        view.active_label().as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );
    assert!(view.badges.is_empty());

    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

/// T14 acceptance: a missing local agent dir yields Unknown without error or panic.
#[test]
fn local_mode_missing_agent_dir_is_unknown_without_panic() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing-agent");
    let mut app = App::local(config_with_agent_dir(&missing));
    let _ = app.update(Message::OpenSubs);
    assert_eq!(app.page(), AppPage::Subs);

    let view = app.subs_view();
    assert_eq!(view.state, SubsState::Unknown);
    assert_eq!(view.active, None);
    assert_eq!(view.fallback, None);
    assert_eq!(view.checked_at, 0);
    assert!(view.badges.is_empty());
    assert!(!view.active_badge_red);

    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}

struct FakeState {
    subs_result: Value,
    subs_calls: Vec<Value>,
}

struct FakeDaemon {
    _dir: TempDir,
    socket: PathBuf,
    state: Arc<Mutex<FakeState>>,
    subscriptions: Arc<Mutex<Vec<UnixStream>>>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl FakeDaemon {
    fn start(subs_result: Value) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("hived.sock");
        let listener = UnixListener::bind(&socket).expect("bind fake daemon socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking fake daemon listener");
        let state = Arc::new(Mutex::new(FakeState {
            subs_result,
            subs_calls: Vec::new(),
        }));
        let subscriptions = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_state = Arc::clone(&state);
        let accept_subscriptions = Arc::clone(&subscriptions);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            while !accept_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = Arc::clone(&accept_state);
                        let subscriptions = Arc::clone(&accept_subscriptions);
                        thread::spawn(move || handle_connection(stream, state, subscriptions));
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
            subscriptions,
            stop,
            accept_thread: Some(accept_thread),
        }
    }

    fn subs_calls(&self) -> Vec<Value> {
        lock(&self.state).subs_calls.clone()
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let streams: Vec<UnixStream> = std::mem::take(&mut *lock(&self.subscriptions));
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

fn handle_connection(
    mut stream: UnixStream,
    state: Arc<Mutex<FakeState>>,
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
            "sessions.list" => send_response(&mut stream, &id, json!([])),
            "subs.status" => {
                let result = {
                    let mut state = lock(&state);
                    state.subs_calls.push(params);
                    state.subs_result.clone()
                };
                send_response(&mut stream, &id, result);
            }
            "events.subscribe" => {
                send_response(&mut stream, &id, json!({}));
                if let Ok(clone) = stream.try_clone() {
                    lock(&subscriptions).push(clone);
                }
            }
            _ => send_response(&mut stream, &id, json!({})),
        }
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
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

/// T14 / spec §10: the app requests `subs.status` from the daemon and displays its result.
#[test]
fn app_shows_daemon_subs_status_and_badges() {
    let _env = SandboxEnv::new();
    let daemon = FakeDaemon::start(json!({
        "active": {"provider": ACTIVE_PROVIDER, "model": ACTIVE_MODEL},
        "fallback": {"provider": "qwen", "model": "deepseek-v4.1-flash-1017"},
        "checked_at": 1_764_999_000,
        "providers": [
            {"provider": ACTIVE_PROVIDER, "readiness": "ready", "reason": null},
            {"provider": "qwen", "readiness": "not_ready", "reason": "expired"}
        ]
    }));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status after connecting: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenSubs);
    assert_eq!(app.page(), AppPage::Subs);
    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing() && app.subs_view().state == SubsState::Loaded
    });
    assert!(
        loaded,
        "subs.status did not arrive; status={:?}",
        app.status()
    );
    assert!(
        app.status().is_none(),
        "subs.status error: {:?}",
        app.status()
    );

    let view = app.subs_view();
    assert_eq!(view.state, SubsState::Loaded);
    assert_eq!(view.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(view.fallback, Some(sub("qwen", "deepseek-v4.1-flash-1017")));
    assert_eq!(view.checked_at, 1_764_999_000);
    assert_eq!(
        view.active_label().as_deref(),
        Some("opencode-go · deepseek-v4.1-flash")
    );
    assert_eq!(view.badges.len(), 2);
    assert_eq!(view.badges[0].provider, ACTIVE_PROVIDER);
    assert_eq!(view.badges[0].label, "ready");
    assert_eq!(view.badges[1].provider, "qwen");
    assert_eq!(view.badges[1].label, "not_ready");
    assert_eq!(view.badges[1].reason.as_deref(), Some("expired"));
    assert!(!view.active_badge_red);

    assert_eq!(daemon.subs_calls(), vec![json!({"refresh": false})]);

    let _ = app.update(Message::RefreshSubs);
    let refreshed = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing()
    });
    assert!(refreshed, "refresh did not finish");
    assert_eq!(
        daemon.subs_calls(),
        vec![json!({"refresh": false}), json!({"refresh": true})]
    );
    assert_eq!(app.subs_view().state, SubsState::Loaded);
    assert!(app.status().is_none(), "refresh error: {:?}", app.status());

    {
        let element = app.view();
        let tree = Tree::new(&element);
        assert!(count_nodes(&tree) > 0);
    }

    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}

/// UC-10 / T14: a recent quota error from `subs.status` turns the active badge red.
#[test]
fn app_subs_status_quota_error_turns_active_badge_red() {
    let _env = SandboxEnv::new();
    let now = now_unix();
    let daemon = FakeDaemon::start(json!({
        "active": {"provider": ACTIVE_PROVIDER, "model": ACTIVE_MODEL},
        "fallback": null,
        "checked_at": 1_764_999_000,
        "providers": [
            {"provider": ACTIVE_PROVIDER, "readiness": "ready", "reason": null}
        ],
        "quota_errors": [
            {"provider": ACTIVE_PROVIDER, "reason": "insufficient balance", "ts": now}
        ]
    }));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let _ = app.update(Message::OpenSubs);
    let loaded = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing() && app.subs_view().state == SubsState::Loaded
    });
    assert!(
        loaded,
        "subs.status did not arrive; status={:?}",
        app.status()
    );

    let view = app.subs_view();
    assert_eq!(view.state, SubsState::Loaded);
    assert!(view.active_badge_red);

    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}

/// Spec §12: a malformed `subs.status` response shows a readable status line and falls back to
/// local data without panicking.
#[test]
fn app_subs_status_error_falls_back_to_local_data() {
    let _env = SandboxEnv::new();
    let agent_dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(agent_dir.path());
    let daemon = FakeDaemon::start(json!({"active": "not-an-object"}));
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config.pi.agent_dir = agent_dir.path().display().to_string();
    let mut app = App::with_socket(daemon.socket.clone(), config);
    let _ = app.update(Message::OpenSubs);
    let finished = pump_until(&mut app, Duration::from_secs(2), |app| {
        !app.subs_refreshing()
    });
    assert!(finished, "subs.status error did not arrive");

    let status = app.status().expect("readable error status line");
    assert!(
        !status.contains('\n'),
        "status must be one line: {status:?}"
    );
    assert!(
        status.contains(hive_ui::i18n::request_failed()),
        "unexpected status: {status:?}"
    );
    let view = app.subs_view();
    assert_eq!(view.state, SubsState::Loaded);
    assert_eq!(view.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert!(view.badges.is_empty());

    drop(app);
    let mut daemon = daemon;
    daemon.shutdown();
}
