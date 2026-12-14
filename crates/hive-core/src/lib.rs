//! hive domain model: projects, sessions, configuration and XDG paths.

pub mod config;
pub mod domain;
pub mod paths;

pub use config::{Config, ConfigError};
pub use domain::{Project, SessionId, SessionState, SessionSummary, UnknownSessionState};
pub use paths::{Paths, PathsError};

/// hive version, taken from the crate package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
