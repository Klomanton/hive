//! Desktop notifications and the bar status file, see spec §11 and plan T13.
//!
//! Notifications are emitted on `waiting_user`, `done` and `error` transitions (configurable),
//! subject to the UI focus rule and a per-`(session, status)` deduplication window. The daemon
//! also maintains `~/.local/state/hive/status.json`, an atomic snapshot read by the bar widget.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use hive_core::config::Notifications;
use hive_core::{SessionId, SessionState};

/// One notification per `(session_id, state)` is allowed within this window (milliseconds).
pub const DEDUP_WINDOW_MS: u64 = 30_000;

/// Minimum interval between writes of `status.json` (milliseconds), see spec §11.
pub const STATUS_WRITE_INTERVAL_MS: u64 = 1_000;

/// Errors produced while serializing or writing the bar status file.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// A session state transition handed to the notifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyEvent {
    pub session_id: SessionId,
    pub project: String,
    pub title: Option<String>,
    pub state: SessionState,
    /// True for a step of an orchestrated run (pipeline step).
    pub orchestrated: bool,
    /// Identifier of the orchestrated run shared by all its steps.
    pub orchestration_id: Option<String>,
    /// True when the session was started from the hive UI (as opposed to a pipeline step).
    pub launched_from_ui: bool,
}

/// A notification ready to be shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub session_id: SessionId,
    pub state: SessionState,
    /// Session title when present, otherwise the project name.
    pub title: String,
    /// Short human-readable description containing the project and the new state.
    pub body: String,
}

/// Applies the spec §11 notification rules to state transitions.
///
/// Rules, in order:
/// 1. Notifications are disabled when `config.enabled` is false.
/// 2. Only states listed in `config.on` are notifyable; matching against
///    [`SessionState::as_str`] is ASCII case-insensitive.
/// 3. `done` is only notifyable for sessions launched from the UI
///    (`launched_from_ui == true`). Pipeline steps are aggregated per orchestration run:
///    for an event with `orchestrated == true` and a non-`None` `orchestration_id`, only the
///    first `done` event of that group may emit a notification; later `done` events with the
///    same `orchestration_id` are suppressed regardless of the dedup window until the group
///    ends (see [`Notifier::finish_orchestration`]) or a different orchestration id is seen.
///    A non-orchestrated `done` with `launched_from_ui == false` is suppressed.
/// 4. When `config.only_when_unfocused` is true, an event is suppressed only if the window is
///    focused (`window_focused == true`) **and** the session is the active tab
///    (`active_session == Some(event.session_id)`). Unfocused windows and non-active sessions
///    notify.
/// 5. Within [`DEDUP_WINDOW_MS`], a second notification for the same
///    `(session_id, state)` pair is suppressed while the elapsed time since the last emitted
///    notification is strictly less than the window; an elapsed time equal to or greater than
///    the window allows a new notification. Suppressed events do not refresh the dedup clock.
///
/// A new notifier starts with the window unfocused (`window_focused = false`) and no active
/// session until the UI reports its state via [`Notifier::set_ui_focus`].
#[allow(dead_code)]
pub struct Notifier {
    config: Notifications,
    window_focused: bool,
    active_session: Option<SessionId>,
    last_notified: HashMap<(SessionId, SessionState), u64>,
    orchestration_done: HashSet<String>,
}

impl Notifier {
    /// Builds a notifier from the `[notifications]` configuration.
    pub fn new(_config: Notifications) -> Self {
        todo!("T13: build a notifier from the notifications config")
    }

    /// Updates the UI focus state: whether the main window is focused and which session tab is
    /// active. Called on window focus changes and tab switches.
    pub fn set_ui_focus(&mut self, _window_focused: bool, _active_session: Option<SessionId>) {
        todo!("T13: update UI focus state")
    }

    /// Marks an orchestrated run as finished so a later run may notify again, even if it reuses
    /// the same orchestration id.
    pub fn finish_orchestration(&mut self, _orchestration_id: &str) {
        todo!("T13: finish orchestration aggregation")
    }

    /// Applies all notification rules to a state transition and returns a notification when one
    /// should be shown at `now_ms` (milliseconds, monotonic clock of the caller).
    pub fn on_state_change(&mut self, _event: &NotifyEvent, _now_ms: u64) -> Option<Notification> {
        todo!("T13: apply notification rules and emit a notification")
    }
}

/// Snapshot written to `~/.local/state/hive/status.json`, see spec §11.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusFile {
    /// Unix time in seconds when the snapshot was produced.
    pub updated_at: i64,
    pub daemon: DaemonInfo,
    pub counts: StatusCounts,
    pub sessions: Vec<StatusSession>,
    pub subs: StatusSubs,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DaemonInfo {
    pub pid: u32,
    pub version: String,
}

/// Aggregated session counts; `waiting` counts `waiting_user` sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusCounts {
    pub running: u64,
    pub waiting: u64,
    pub error: u64,
    pub queued: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusSession {
    pub id: SessionId,
    pub project: String,
    pub title: String,
    /// Serialized in snake_case, e.g. `"waiting_user"`.
    pub state: SessionState,
    /// Unix time in seconds when the session entered `state`.
    pub since: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusSubs {
    pub active: Option<StatusSub>,
    pub fallback: Option<StatusSub>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusSub {
    pub provider: String,
    pub model: String,
}

/// Writes `status.json` atomically (temporary file in the same directory, then rename), at most
/// once per [`STATUS_WRITE_INTERVAL_MS`].
#[allow(dead_code)]
pub struct StatusWriter {
    path: PathBuf,
    last_written_ms: Option<u64>,
}

impl StatusWriter {
    /// Creates a writer for `path`.
    pub fn new(_path: impl Into<PathBuf>) -> Self {
        todo!("T13: create a status writer")
    }

    /// Writes `status` when at least [`STATUS_WRITE_INTERVAL_MS`] have passed since the last
    /// write (or when nothing has been written yet). Returns whether a write happened.
    pub fn maybe_write(&mut self, _now_ms: u64, _status: &StatusFile) -> Result<bool, NotifyError> {
        todo!("T13: throttle and write the status file")
    }
}

/// Writes `status` to `path` atomically: serialize to JSON, write a temporary file in the same
/// directory, then rename it over `path`. No temporary file is left behind on success.
pub fn write_status_file(_path: &Path, _status: &StatusFile) -> Result<(), NotifyError> {
    todo!("T13: atomically write the status file")
}
