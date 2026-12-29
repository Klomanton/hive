//! `hived`: the hive daemon, see spec §4 and plan T6.
//!
//! The daemon owns the SQLite database, the pi processes and the unix socket. Clients speak
//! JSONL over the socket (`hive-ipc`); pi processes are spawned and supervised here.

pub mod logging;
pub mod modules;
pub mod notify;
pub mod program_status;
pub mod server;
pub mod subs;
pub mod supervisor;
pub mod titles;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self as std_mpsc, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use hive_core::scheduling::{Scheduler, SchedulingConfig};
use hive_core::subs::{load_from_agent_dir, QuotaLog, SubsCache, Subscription};
use hive_core::{Config, Paths, SessionId, SessionState, SessionSummary};
use hive_ipc::{Event, IpcError};
use hive_mod_api::Registry;
use hive_store::Store;
use tokio::sync::mpsc;

use crate::logging::Logger;
use crate::modules::{
    registry_from_config, ActionQueue, EventPublisher, LogHook, ModuleCache, ModuleHost,
    SystemClock, WriteHook, DEFAULT_TIMEOUT,
};
use crate::notify::{
    write_status_file, DaemonInfo, Notification, Notifier, NotifyEvent, StatusCounts, StatusFile,
    StatusSession, StatusSub, StatusSubs, StatusWriter,
};
use crate::supervisor::{ConsoleSession, Update};

/// How many events are retained for `events.subscribe` replay.
pub const EVENT_RING_CAP: usize = 1000;

/// Command-line and test configuration of the daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DaemonOptions {
    /// Unix socket path, default `$XDG_RUNTIME_DIR/hive/hived.sock`.
    pub socket_path: Option<PathBuf>,
    /// Database path, default `~/.local/share/hive/hive.db`.
    pub db_path: Option<PathBuf>,
    /// pi binary to spawn, default `pi.binary` from the config (tests use fake-pi).
    pub pi_bin: Option<PathBuf>,
    /// Extra arguments appended to every pi command line (tests pass `--scenario <path>`).
    pub pi_extra_args: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store error: {0}")]
    Store(#[from] hive_store::StoreError),
    #[error("config error: {0}")]
    Config(#[from] hive_core::ConfigError),
    #[error("paths error: {0}")]
    Paths(#[from] hive_core::PathsError),
    #[error("daemon is already running on {0}")]
    AlreadyRunning(String),
    #[error("session not found: {0}")]
    SessionNotFound(String),
}

/// Ring buffer of published events plus live subscriber channels, see spec §6.
///
/// Each subscriber gets an unbounded channel. Ephemeral high-volume streams (for example
/// `session.output`) are therefore not back-pressured: a slow/stuck client can accumulate
/// pending chunks in daemon memory. This is accepted for v1 rather than risking dropped or
/// reordered console output; ephemeral events never enter the replay ring or advance `seq`.
#[derive(Debug, Default)]
pub struct EventBus {
    next_seq: u64,
    ring: VecDeque<Event>,
    subscribers: Vec<mpsc::UnboundedSender<Event>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn latest_seq(&self) -> u64 {
        self.next_seq
    }

    /// Assigns the next `seq`, stores the event and fans it out to subscribers.
    pub fn publish(&mut self, event: &str, data: serde_json::Value) -> Event {
        self.next_seq += 1;
        let record = Event::with_seq(event, data, self.next_seq);
        self.ring.push_back(record.clone());
        while self.ring.len() > EVENT_RING_CAP {
            self.ring.pop_front();
        }
        self.subscribers
            .retain(|subscriber| subscriber.send(record.clone()).is_ok());
        record
    }

    /// Fans out an event to current subscribers without assigning a `seq` or touching the ring.
    ///
    /// Used for high-volume ephemeral streams such as `session.output` that must never pollute
    /// the replay ring or the events store. Delivery uses per-subscriber unbounded channels;
    /// see [`EventBus`] for the slow-consumer memory trade-off.
    pub fn publish_ephemeral(&mut self, event: &str, data: serde_json::Value) -> Event {
        let record = Event::new(event, data);
        self.subscribers
            .retain(|subscriber| subscriber.send(record.clone()).is_ok());
        record
    }

    /// Registers a subscriber and returns the retained events it should see first.
    ///
    /// Without `since` the whole retained ring is replayed (bounded); with `since = s` events
    /// after `s` are replayed and a gap older than the ring asks for a `state.snapshot` resync.
    pub fn subscribe(
        &mut self,
        since: Option<u64>,
    ) -> Result<(Vec<Event>, mpsc::UnboundedReceiver<Event>), IpcError> {
        let oldest = self
            .ring
            .front()
            .and_then(|event| event.seq)
            .unwrap_or(self.next_seq + 1);
        let from = match since {
            None => oldest,
            Some(since) => {
                if since > self.next_seq {
                    return Err(IpcError::invalid_request(format!(
                        "since={since} is ahead of the stream (latest seq is {})",
                        self.next_seq
                    )));
                }
                if since + 1 < oldest {
                    return Err(IpcError::resync_required(
                        "requested events are no longer retained; fetch state.snapshot",
                    ));
                }
                since + 1
            }
        };
        let replay: Vec<Event> = self
            .ring
            .iter()
            .filter(|event| event.seq.unwrap_or(0) >= from)
            .cloned()
            .collect();
        let (sender, receiver) = mpsc::unbounded_channel();
        self.subscribers.push(sender);
        Ok((replay, receiver))
    }
}

/// Snapshot of a session that recently ended but should still appear in `status.json`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EndedSession {
    pub state: SessionState,
    pub since: i64,
    pub ended_at: i64,
}

/// Spawn data kept for a session that the concurrency scheduler queued until a slot frees.
///
/// The subscription choice made by the scheduler is routing metadata only in v1: it is not
/// persisted here because the daemon does not auto-switch the session model (ADR 8, spec §10).
#[derive(Debug, Clone)]
pub(crate) struct PendingStart {
    pub project_path: PathBuf,
    pub name: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub preset: Option<String>,
    pub initial_prompt: Option<String>,
}

/// How long recently ended sessions stay in the bar status snapshot.
pub(crate) const ENDED_SESSION_TTL_SECS: i64 = 600;
/// Maximum number of recently ended sessions kept in the bar status snapshot.
pub(crate) const ENDED_SESSIONS_CAP: usize = 100;

/// Blocking jobs offloaded from the async daemon actor / IPC handlers.
enum WorkerJob {
    Notify(Notification),
    TestNotify,
    FlushStatus,
    WriteStatusNow,
}

struct Worker {
    sender: Mutex<Option<Sender<WorkerJob>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

/// Shared daemon state.
pub struct Daemon {
    pub options: DaemonOptions,
    pub paths: Paths,
    pub config: Config,
    pub store: Arc<Mutex<Store>>,
    pub module_host: Arc<ModuleHost>,
    pub module_cache: Arc<ModuleCache>,
    pub action_queue: Mutex<ActionQueue>,
    pub(crate) module_registry: Arc<Registry>,
    pub sessions: Mutex<HashMap<SessionId, Arc<ConsoleSession>>>,
    pub scheduler: Mutex<Scheduler>,
    pub(crate) pending_starts: Mutex<HashMap<SessionId, PendingStart>>,
    pub(crate) title_tasks: Mutex<HashSet<SessionId>>,
    /// Serializes claiming a queued session for spawn against closing it while still queued.
    pub(crate) queued_start_gate: Mutex<()>,
    pub bus: Mutex<EventBus>,
    pub updates: mpsc::UnboundedSender<Update>,
    pub shutdown: tokio::sync::Notify,
    pub logger: Logger,
    pub started_at: i64,
    pub notifier: Mutex<Notifier>,
    pub status_writer: Mutex<StatusWriter>,
    pub status_path: PathBuf,
    pub status_dirty: AtomicBool,
    pub(crate) action_drain_active: AtomicBool,
    pub session_since: Mutex<HashMap<SessionId, i64>>,
    pub subs_cache: Mutex<SubsCache>,
    pub quota_log: Mutex<QuotaLog>,
    pub(crate) ended_sessions: Mutex<HashMap<SessionId, EndedSession>>,
    worker: Worker,
}

impl Daemon {
    /// Builds the daemon state and the receiver of supervisor updates.
    pub fn new(
        options: DaemonOptions,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Update>), DaemonError> {
        let mut paths = Paths::from_env()?;
        if let Some(socket) = &options.socket_path {
            paths.socket_file = socket.clone();
            if let Some(parent) = socket.parent() {
                paths.runtime_dir = parent.to_path_buf();
            }
            paths.pid_file = paths.runtime_dir.join("hived.pid");
        }
        if let Some(db) = &options.db_path {
            paths.db_file = db.clone();
            if let Some(parent) = db.parent() {
                paths.data_dir = parent.to_path_buf();
            }
            paths.logs_dir = paths.data_dir.join("logs");
        }
        let config = match Config::load(&paths.config_file) {
            Ok(config) => config,
            Err(hive_core::ConfigError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let mut config = Config::default();
                // Without a config file the bar status lives next to the other state files
                // (respecting HIVE_STATE_DIR in tests) instead of the literal home path.
                config.bar.status_file = paths.status_file.to_string_lossy().into_owned();
                config
            }
            Err(err) => return Err(err.into()),
        };
        for dir in [
            &paths.runtime_dir,
            &paths.logs_dir,
            &paths.data_dir,
            &paths.state_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        let configured_status = config.bar.status_file.trim();
        let status_path = if configured_status.is_empty() {
            paths.status_file.clone()
        } else {
            Paths::expand_tilde(configured_status)
        };
        let notifier = Notifier::new(config.notifications.clone());
        let status_writer = StatusWriter::new(status_path.clone());
        let store = Arc::new(Mutex::new(hive_store::open_with_busy_retry(
            &paths.db_file,
        )?));
        let logger = Logger::new(&paths.logs_dir)?;
        let subs_cache = Mutex::new(SubsCache::new(Paths::expand_tilde(&config.pi.agent_dir)));
        let quota_log = Mutex::new(QuotaLog::default());
        // Clamp 0 to 1: a limit of zero would queue every session forever and deadlock all runs.
        let max_concurrent = config.general.max_concurrent_sessions.max(1);
        let scheduler = Mutex::new(Scheduler::new(SchedulingConfig { max_concurrent }));
        let pending_starts = Mutex::new(HashMap::new());
        let (updates, updates_rx) = mpsc::unbounded_channel();
        let (worker_tx, worker_rx) = std_mpsc::channel();
        let (module_registry, module_warnings) = registry_from_config(&config);
        let enabled_modules = config.modules.enabled.clone();
        let daemon = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let publisher_weak = weak.clone();
            let publisher: EventPublisher =
                Arc::new(move |event: &str, data: serde_json::Value| {
                    if let Some(daemon) = publisher_weak.upgrade() {
                        daemon.publish(event, data);
                    }
                });
            let module_host = Arc::new(
                ModuleHost::new(Arc::clone(&module_registry))
                    .with_publisher(publisher)
                    .with_store(Arc::clone(&store))
                    .with_enabled(enabled_modules),
            );
            let module_cache = Arc::new(ModuleCache::new(Arc::clone(&store)));
            let write_weak = weak.clone();
            let write_hook: WriteHook = Arc::new(move |module_id: &str| {
                if let Some(daemon) = write_weak.upgrade() {
                    match daemon.module_cache.invalidate(module_id) {
                        Ok(()) => {
                            daemon.publish(
                                hive_ipc::event_names::MODULES_ITEMS_UPDATED,
                                serde_json::json!({
                                    "module": module_id,
                                    "invalidated": true,
                                }),
                            );
                        }
                        Err(err) => daemon.log(
                            "warn",
                            &format!("cannot invalidate module cache for `{module_id}`: {err}"),
                        ),
                    }
                }
            });
            let log_weak = weak.clone();
            let log_hook: LogHook = Arc::new(move |level: &str, message: &str| {
                if let Some(daemon) = log_weak.upgrade() {
                    daemon.log(level, message);
                }
            });
            let action_queue = Mutex::new(
                ActionQueue::new(
                    Arc::clone(&store),
                    Arc::clone(&module_host),
                    Arc::new(SystemClock),
                )
                .with_write_hook(write_hook)
                .with_logger(log_hook),
            );
            Self {
                options,
                paths,
                config,
                store: Arc::clone(&store),
                module_host,
                module_cache,
                action_queue,
                module_registry,
                sessions: Mutex::new(HashMap::new()),
                scheduler,
                pending_starts,
                title_tasks: Mutex::new(HashSet::new()),
                queued_start_gate: Mutex::new(()),
                bus: Mutex::new(EventBus::new()),
                updates,
                shutdown: tokio::sync::Notify::new(),
                logger,
                started_at: hive_core::domain::now_unix(),
                notifier: Mutex::new(notifier),
                status_writer: Mutex::new(status_writer),
                status_path,
                status_dirty: AtomicBool::new(false),
                action_drain_active: AtomicBool::new(false),
                session_since: Mutex::new(HashMap::new()),
                subs_cache,
                quota_log,
                ended_sessions: Mutex::new(HashMap::new()),
                worker: Worker {
                    sender: Mutex::new(Some(worker_tx)),
                    handle: Mutex::new(None),
                },
            }
        });
        for warning in &module_warnings {
            daemon.log("warn", warning);
        }
        apply_module_config(&daemon);
        let worker_daemon = Arc::downgrade(&daemon);
        let worker_handle = std::thread::Builder::new()
            .name("hive-worker".to_owned())
            .spawn(move || worker_loop(worker_daemon, worker_rx))?;
        *lock(&daemon.worker.handle) = Some(worker_handle);
        Ok((daemon, updates_rx))
    }

    /// Publishes one event to all subscribers and returns the stored record.
    pub fn publish(&self, event: &str, data: serde_json::Value) -> Event {
        lock(&self.bus).publish(event, data)
    }

    /// Publishes an ephemeral event to current subscribers only (no ring, no `seq`).
    pub fn publish_ephemeral(&self, event: &str, data: serde_json::Value) -> Event {
        lock(&self.bus).publish_ephemeral(event, data)
    }

    pub fn log(&self, level: &str, message: &str) {
        self.logger.log(level, message);
    }

    /// Refreshes the notifier's UI focus view from `state_dir/focus.json` (with the legacy
    /// `state_dir/focus` session file as fallback).
    pub fn refresh_ui_focus(&self) {
        let (focused, active) = read_ui_focus(&self.paths.state_dir);
        lock(&self.notifier).set_ui_focus(focused, active);
    }

    /// Records a session state transition: updates the per-session `since` clock, feeds the
    /// notifier, delivers a desktop notification when one is emitted, and schedules the bar
    /// status snapshot for writing.
    pub fn record_state_transition(&self, session_id: &SessionId, state: SessionState) {
        let now = hive_core::domain::now_unix();
        lock(&self.session_since).insert(session_id.clone(), now);

        let summary = lock(&self.store).session(session_id).ok().flatten();
        let project = summary.as_ref().map(project_name).unwrap_or_default();
        let title = summary.and_then(|summary| summary.title);

        self.refresh_ui_focus();
        let event = NotifyEvent {
            session_id: session_id.clone(),
            project,
            title,
            state,
        };
        let notification = lock(&self.notifier).on_state_change(&event, now_unix_ms());
        if let Some(notification) = notification {
            self.log(
                "info",
                &format!(
                    "notification {} session={}",
                    notification.state.as_str(),
                    notification.session_id.as_str()
                ),
            );
            self.enqueue_worker(WorkerJob::Notify(notification));
        }

        self.schedule_status_flush();
    }

    fn enqueue_worker(&self, job: WorkerJob) {
        if let Some(sender) = lock(&self.worker.sender).as_ref() {
            let _ = sender.send(job);
        }
    }

    /// Marks the status snapshot dirty and asks the background worker to flush it when due.
    pub fn schedule_status_flush(&self) {
        self.status_dirty.store(true, Ordering::Release);
        self.enqueue_worker(WorkerJob::FlushStatus);
    }

    /// Asks the background worker to flush `status.json` if it is currently marked dirty.
    pub fn request_status_flush(&self) {
        self.enqueue_worker(WorkerJob::FlushStatus);
    }

    /// Stops the background worker thread and waits for it to finish pending jobs.
    pub fn shutdown_worker(&self) {
        let sender = lock(&self.worker.sender).take();
        drop(sender);
        let handle = lock(&self.worker.handle).take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    /// Builds the current `status.json` snapshot from the daemon's live and recently ended
    /// sessions, stored metadata and subscription files.
    pub fn status_snapshot(&self) -> StatusFile {
        let now = hive_core::domain::now_unix();
        let live: HashMap<SessionId, SessionState> = lock(&self.sessions)
            .iter()
            .map(|(id, session)| (id.clone(), session.state()))
            .collect();
        let since = lock(&self.session_since).clone();
        let mut entries: Vec<(SessionId, SessionState, Option<i64>)> = live
            .iter()
            .map(|(id, state)| (id.clone(), *state, since.get(id).copied()))
            .collect();
        {
            let ended = lock(&self.ended_sessions);
            for (id, snapshot) in ended.iter() {
                if !live.contains_key(id) {
                    entries.push((id.clone(), snapshot.state, Some(snapshot.since)));
                }
            }
        }
        let mut counts = StatusCounts {
            running: 0,
            waiting: 0,
            error: 0,
            queued: 0,
        };
        let mut sessions = Vec::with_capacity(entries.len());
        {
            let store = lock(&self.store);
            for (id, state, since_opt) in entries {
                // `Compacting` is a flag on top of a run, so it counts as running.
                match state {
                    SessionState::Running | SessionState::Compacting => counts.running += 1,
                    SessionState::WaitingUser => counts.waiting += 1,
                    SessionState::Error => counts.error += 1,
                    SessionState::Queued => counts.queued += 1,
                    _ => {}
                }
                let summary = store.session(&id).ok().flatten();
                let project = summary
                    .as_ref()
                    .map(project_name)
                    .unwrap_or_else(|| id.as_str().to_owned());
                let title = summary
                    .as_ref()
                    .and_then(|summary| summary.title.clone())
                    .unwrap_or_else(|| project.clone());
                let since_ts = since_opt
                    .or_else(|| summary.as_ref().map(|summary| summary.updated_at))
                    .unwrap_or(now);
                sessions.push(StatusSession {
                    id,
                    project,
                    title,
                    state,
                    since: since_ts,
                });
            }
        }
        sessions.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));

        let agent_dir = Paths::expand_tilde(&self.config.pi.agent_dir);
        let subs = load_from_agent_dir(&agent_dir);
        StatusFile {
            updated_at: now,
            daemon: DaemonInfo {
                pid: std::process::id(),
                version: hive_ipc::DAEMON_VERSION.to_owned(),
            },
            counts,
            sessions,
            subs: StatusSubs {
                active: subs.active.map(status_sub),
                fallback: subs.fallback.map(status_sub),
                checked_at: subs.checked_at,
            },
        }
    }

    /// Writes the pending status snapshot if the 1 s writer throttle allows it. A throttled
    /// write stays pending for the periodic daemon task.
    pub fn flush_status(&self) -> bool {
        if !self.status_dirty.swap(false, Ordering::AcqRel) {
            return false;
        }
        let now_ms = now_unix_ms();
        if !lock(&self.status_writer).is_due(now_ms) {
            self.status_dirty.store(true, Ordering::Release);
            return false;
        }
        let status = self.status_snapshot();
        let result = lock(&self.status_writer).maybe_write(now_ms, &status);
        match result {
            Ok(true) => {
                self.log(
                    "info",
                    &format!("status.json written path={}", self.status_path.display()),
                );
                true
            }
            Ok(false) => {
                self.status_dirty.store(true, Ordering::Release);
                false
            }
            Err(err) => {
                self.status_dirty.store(true, Ordering::Release);
                self.log("warn", &format!("status.json write failed: {err}"));
                false
            }
        }
    }

    /// Writes the current status snapshot immediately, bypassing the writer throttle.
    pub fn write_status_now(&self) -> bool {
        let _ = self.status_dirty.swap(false, Ordering::AcqRel);
        let status = self.status_snapshot();
        match write_status_file(&self.status_path, &status) {
            Ok(()) => {
                self.log(
                    "info",
                    &format!("status.json written path={}", self.status_path.display()),
                );
                true
            }
            Err(err) => {
                self.log("warn", &format!("status.json write failed: {err}"));
                false
            }
        }
    }
}

/// Applies `[modules.<id>]` sections from the parsed config file to enabled modules.
///
/// A rejected config is logged and recorded as the module's last error; the daemon keeps
/// starting so sessions remain available.
fn apply_module_config(daemon: &Daemon) {
    let Ok(text) = std::fs::read_to_string(&daemon.paths.config_file) else {
        return;
    };
    let Ok(root) = text.parse::<toml::Value>() else {
        return;
    };
    let Some(modules) = root.get("modules").and_then(toml::Value::as_table) else {
        return;
    };
    for id in daemon.module_registry.ids() {
        if !daemon
            .config
            .modules
            .enabled
            .iter()
            .any(|enabled| enabled == &id)
        {
            continue;
        }
        let Some(section) = modules.get(&id) else {
            continue;
        };
        if let Err(err) = daemon
            .module_host
            .call_configure(&id, section, DEFAULT_TIMEOUT)
        {
            daemon.log("warn", &format!("module `{id}` config rejected: {err}"));
        }
    }
}

#[derive(Debug, serde::Deserialize)]
struct FocusFile {
    focused: bool,
    #[serde(default)]
    session: Option<String>,
}

fn read_ui_focus(state_dir: &Path) -> (bool, Option<SessionId>) {
    if let Ok(text) = std::fs::read_to_string(state_dir.join("focus.json")) {
        if let Ok(focus) = serde_json::from_str::<FocusFile>(&text) {
            return (
                focus.focused,
                focus
                    .session
                    .filter(|id| !id.trim().is_empty())
                    .map(SessionId::new),
            );
        }
    }
    if let Ok(text) = std::fs::read_to_string(state_dir.join("focus")) {
        if let Some(id) = text
            .lines()
            .next()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            return (false, Some(SessionId::new(id)));
        }
    }
    (false, None)
}

fn project_name(summary: &SessionSummary) -> String {
    summary
        .project_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| summary.project_path.to_string_lossy().into_owned())
}

fn status_sub(subscription: Subscription) -> StatusSub {
    StatusSub {
        provider: subscription.provider,
        model: subscription.model,
    }
}

fn deliver_desktop_notification(notification: &Notification) {
    let _ = notify_rust::Notification::new()
        .appname("hive")
        .summary(&notification.title)
        .body(&notification.body)
        .show();
}

fn worker_loop(daemon: Weak<Daemon>, jobs: Receiver<WorkerJob>) {
    while let Ok(job) = jobs.recv() {
        let Some(daemon) = daemon.upgrade() else {
            break;
        };
        match job {
            WorkerJob::Notify(notification) => deliver_desktop_notification(&notification),
            WorkerJob::TestNotify => {
                let _ = notify_rust::Notification::new()
                    .appname("hive")
                    .summary("hive test notification")
                    .body("Notifications are working")
                    .show();
            }
            WorkerJob::FlushStatus => {
                daemon.flush_status();
            }
            WorkerJob::WriteStatusNow => {
                daemon.write_status_now();
            }
        }
    }
}

pub(crate) fn notify_test(daemon: &Daemon) -> serde_json::Value {
    daemon.log("info", "notification test session=notify.test state=test");
    daemon.enqueue_worker(WorkerJob::TestNotify);
    daemon.enqueue_worker(WorkerJob::WriteStatusNow);
    serde_json::json!({})
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Locks a std mutex and recovers from poisoning instead of panicking.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts the daemon and serves until shutdown (`daemon.shutdown` or SIGTERM/SIGINT).
pub fn run(options: DaemonOptions) -> Result<(), DaemonError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(server::serve(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ephemeral_events_fan_out_without_entering_ring_or_advancing_seq() {
        let mut bus = EventBus::new();
        let (replay, mut subscriber) = bus.subscribe(None).expect("subscribe");
        assert!(replay.is_empty());
        let stored = bus.publish("sessions.created", json!({"id": "s1"}));
        assert_eq!(stored.seq, Some(1));

        let ephemeral = bus.publish_ephemeral("session.output", json!({"seq": 1}));
        assert_eq!(ephemeral.event, "session.output");
        assert_eq!(ephemeral.seq, None);
        assert_eq!(bus.latest_seq(), 1);

        let first = subscriber.try_recv().expect("stored event");
        assert_eq!(first.event, "sessions.created");
        let second = subscriber.try_recv().expect("ephemeral event");
        assert_eq!(second.event, "session.output");
        assert_eq!(second.seq, None);

        // A late subscriber sees only the stored event, never the ephemeral one.
        let (late_replay, mut late) = bus.subscribe(None).expect("late subscribe");
        assert_eq!(late_replay.len(), 1);
        assert_eq!(late_replay[0].event, "sessions.created");
        assert!(late_replay
            .iter()
            .all(|event| event.event != "session.output"));
        assert!(late.try_recv().is_err());
        bus.publish_ephemeral("session.output", json!({"seq": 2}));
        let live = late.try_recv().expect("live ephemeral event");
        assert_eq!(live.event, "session.output");
        assert_eq!(live.seq, None);
        let (replay_after, _) = bus.subscribe(None).expect("subscribe after");
        assert_eq!(replay_after.len(), 1);
    }
}
