//! `hived`: the hive daemon, see spec §4 and plan T6.
//!
//! The daemon owns the SQLite database, the pi processes and the unix socket. Only the skeleton
//! exists in wave 1: `run` is implemented in T6.

use std::path::PathBuf;

/// Command-line and test configuration of the daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DaemonOptions {
    /// Unix socket path, default `$XDG_RUNTIME_DIR/hive/hived.sock`.
    pub socket_path: Option<PathBuf>,
    /// Database path, default `~/.local/share/hive/hive.db`.
    pub db_path: Option<PathBuf>,
    /// pi binary to spawn, default `pi` from `PATH` (tests use fake-pi).
    pub pi_bin: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("daemon is not implemented yet (T6)")]
    NotImplemented,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Starts the daemon and serves until shutdown.
pub fn run(_options: DaemonOptions) -> Result<(), DaemonError> {
    todo!("T6: unix socket server, pi supervisor and event subscriptions")
}
