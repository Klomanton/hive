//! hive domain model: projects, sessions, configuration and XDG paths.

pub mod config;
pub mod domain;
pub mod paths;
pub mod scheduling;
pub mod subs;

pub use config::{Config, ConfigError, Language, ThemePreset};
pub use domain::{
    is_auto_session_title, Project, SessionId, SessionState, SessionSummary, UnknownSessionState,
};
pub use paths::{Paths, PathsError};

/// hive version, taken from the crate package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
