//! Core domain types shared by the daemon, the store and the client.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// Identifier of a hive session. It equals the `pi --session-id` value.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SessionId(String);

impl SessionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SessionId {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(s))
    }
}

impl From<String> for SessionId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SessionId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Session state, see spec §7.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Row exists, process not started yet.
    Created,
    /// Waiting for the concurrency limit.
    Queued,
    /// Process started, first running transition not confirmed yet.
    Starting,
    /// pi process alive, no run in progress (just started or a run was cancelled); reported by
    /// pi's OSC 7501 `idle` program status.
    Idle,
    /// pi reports it is working (`working` in OSC 7501).
    Running,
    /// pi is blocked on a dialog, or finished a run / ended it with an error and is waiting for
    /// the user (`blocked`, `done` and `error` in OSC 7501; an error also records `last_error`).
    WaitingUser,
    /// Context compaction in progress. Kept for compatibility; the console supervisor never
    /// emits it.
    Compacting,
    /// Run finished successfully. Kept for compatibility; the console supervisor never emits it
    /// (a finished run maps to `waiting_user`).
    Done,
    /// Provider error, non-zero exit, aborted by the provider.
    Error,
    /// User pressed "Stop".
    Stopped,
    /// The daemon was restarted and the process is gone.
    Interrupted,
}

impl SessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Idle => "idle",
            Self::Running => "running",
            Self::WaitingUser => "waiting_user",
            Self::Compacting => "compacting",
            Self::Done => "done",
            Self::Error => "error",
            Self::Stopped => "stopped",
            Self::Interrupted => "interrupted",
        }
    }

    /// Terminal states never move back to `running` without a resume.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Error | Self::Stopped | Self::Interrupted
        )
    }
}

impl fmt::Display for SessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown session state: {0}")]
pub struct UnknownSessionState(pub String);

impl FromStr for SessionState {
    type Err = UnknownSessionState;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let state = match s {
            "created" => Self::Created,
            "queued" => Self::Queued,
            "starting" => Self::Starting,
            "idle" => Self::Idle,
            "running" => Self::Running,
            "waiting_user" => Self::WaitingUser,
            "compacting" => Self::Compacting,
            "done" => Self::Done,
            "error" => Self::Error,
            "stopped" => Self::Stopped,
            "interrupted" => Self::Interrupted,
            other => return Err(UnknownSessionState(other.to_owned())),
        };
        Ok(state)
    }
}

/// A project is a local repository directory; its absolute path is the key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    pub added_at: i64,
    pub last_used_at: Option<i64>,
}

/// Session metadata as listed by the daemon, see spec §6.1 and §8.2.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionSummary {
    pub id: SessionId,
    pub project_path: PathBuf,
    pub title: Option<String>,
    pub preset: Option<String>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub state: SessionState,
    pub pi_session_id: Option<String>,
    pub pi_session_file: Option<PathBuf>,
    pub created_at: i64,
    pub updated_at: i64,
    pub ended_at: Option<i64>,
    pub last_error: Option<String>,
}

/// Whether a session title is only the GUI's auto placeholder (`Session 7`, `Сессия 7`, empty).
/// Such titles may be replaced by a generated title; any other title was chosen by the user or
/// by a caller (for example a module item title) and must never be overwritten.
pub fn is_auto_session_title(title: Option<&str>) -> bool {
    let Some(title) = title else {
        return true;
    };
    let title = title.trim();
    if title.is_empty() {
        return true;
    }
    let Some(rest) = title
        .strip_prefix("Session")
        .or_else(|| title.strip_prefix("Сессия"))
    else {
        return false;
    };
    let spaces = rest.len() - rest.trim_start_matches(' ').len();
    if spaces == 0 {
        return false;
    }
    let digits = &rest[spaces..];
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Current Unix time in seconds.
pub fn now_unix() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    i64::try_from(secs).unwrap_or(i64::MAX)
}
