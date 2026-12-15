//! `hived`: the hive daemon, see spec §4 and plan T6.
//!
//! The daemon owns the SQLite database, the pi processes and the unix socket. Clients speak
//! JSONL over the socket (`hive-ipc`); pi processes are spawned and supervised here.

pub mod logging;
pub mod modules;
pub mod notify;
pub mod orchestrator_task;
pub mod server;
pub mod supervisor;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use hive_core::{Config, Paths};
use hive_ipc::{Event, IpcError};
use hive_store::Store;
use tokio::sync::mpsc;

use crate::logging::Logger;
use crate::supervisor::{Session, Update};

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

/// Shared daemon state.
pub struct Daemon {
    pub options: DaemonOptions,
    pub paths: Paths,
    pub config: Config,
    pub store: Mutex<Store>,
    pub sessions: Mutex<HashMap<hive_core::SessionId, Arc<Session>>>,
    pub bus: Mutex<EventBus>,
    pub updates: mpsc::UnboundedSender<Update>,
    pub shutdown: tokio::sync::Notify,
    pub logger: Logger,
    pub started_at: i64,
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
                Config::default()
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
        let store = hive_store::open_with_busy_retry(&paths.db_file)?;
        let logger = Logger::new(&paths.logs_dir)?;
        let (updates, updates_rx) = mpsc::unbounded_channel();
        let daemon = Arc::new(Self {
            options,
            paths,
            config,
            store: Mutex::new(store),
            sessions: Mutex::new(HashMap::new()),
            bus: Mutex::new(EventBus::new()),
            updates,
            shutdown: tokio::sync::Notify::new(),
            logger,
            started_at: hive_core::domain::now_unix(),
        });
        Ok((daemon, updates_rx))
    }

    /// Publishes one event to all subscribers and returns the stored record.
    pub fn publish(&self, event: &str, data: serde_json::Value) -> Event {
        lock(&self.bus).publish(event, data)
    }

    pub fn log(&self, level: &str, message: &str) {
        self.logger.log(level, message);
    }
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
