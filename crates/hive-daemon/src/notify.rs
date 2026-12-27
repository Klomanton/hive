//! Desktop notifications and the bar status file, see spec §11 and plan T13.
//!
//! Notifications are emitted for configured session state transitions (`waiting_user`, `done`,
//! `error`, `stopped`, ...), subject to the UI focus rule and a per-`(session, status)`
//! deduplication window. The daemon also maintains `~/.local/state/hive/status.json`, an atomic
//! snapshot read by the bar widget.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
/// 3. When `config.only_when_unfocused` is true, an event is suppressed only if the window is
///    focused (`window_focused == true`) **and** the session is the active tab
///    (`active_session == Some(event.session_id)`). Unfocused windows and non-active sessions
///    notify.
/// 4. Within [`DEDUP_WINDOW_MS`], a second notification for the same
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
}

impl Notifier {
    /// Builds a notifier from the `[notifications]` configuration.
    pub fn new(config: Notifications) -> Self {
        Self {
            config,
            window_focused: false,
            active_session: None,
            last_notified: HashMap::new(),
        }
    }

    /// Updates the UI focus state: whether the main window is focused and which session tab is
    /// active. Called on window focus changes and tab switches.
    pub fn set_ui_focus(&mut self, window_focused: bool, active_session: Option<SessionId>) {
        self.window_focused = window_focused;
        self.active_session = active_session;
    }

    /// Applies all notification rules to a state transition and returns a notification when one
    /// should be shown at `now_ms` (milliseconds, monotonic clock of the caller).
    pub fn on_state_change(&mut self, event: &NotifyEvent, now_ms: u64) -> Option<Notification> {
        // 1. Global switch.
        if !self.config.enabled {
            return None;
        }

        // 2. State must be in config.on (ASCII case-insensitive on the snake_case name).
        let state_name = event.state.as_str();
        if !self
            .config
            .on
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(state_name))
        {
            return None;
        }

        // 3. Focus rule: suppress only the focused window's active tab.
        if self.config.only_when_unfocused
            && self.window_focused
            && self.active_session.as_ref() == Some(&event.session_id)
        {
            return None;
        }

        // 4. Dedup window per (session, state).
        let key = (event.session_id.clone(), event.state);
        if let Some(&last) = self.last_notified.get(&key) {
            if now_ms.saturating_sub(last) < DEDUP_WINDOW_MS {
                return None;
            }
        }

        self.last_notified.insert(key, now_ms);

        let title = event.title.clone().unwrap_or_else(|| event.project.clone());
        let body = format!("{} is now {}", event.project, state_name);
        Some(Notification {
            session_id: event.session_id.clone(),
            state: event.state,
            title,
            body,
        })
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
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            last_written_ms: None,
        }
    }

    /// True when the throttle allows a write at `now_ms` (or nothing has been written yet).
    ///
    /// Callers can check this before building an expensive status snapshot.
    pub fn is_due(&self, now_ms: u64) -> bool {
        match self.last_written_ms {
            Some(last) => now_ms.saturating_sub(last) >= STATUS_WRITE_INTERVAL_MS,
            None => true,
        }
    }

    /// Writes `status` when at least [`STATUS_WRITE_INTERVAL_MS`] have passed since the last
    /// write (or when nothing has been written yet). Returns whether a write happened.
    pub fn maybe_write(&mut self, now_ms: u64, status: &StatusFile) -> Result<bool, NotifyError> {
        if !self.is_due(now_ms) {
            return Ok(false);
        }
        write_status_file(&self.path, status)?;
        self.last_written_ms = Some(now_ms);
        Ok(true)
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `status` to `path` atomically: serialize to JSON, write a temporary file in the same
/// directory, then rename it over `path`. No temporary file is left behind on success.
pub fn write_status_file(path: &Path, status: &StatusFile) -> Result<(), NotifyError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_vec_pretty(status)?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "status.json".to_owned());
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path =
        path.with_file_name(format!(".{}.tmp-{}-{}", file_name, std::process::id(), seq));
    if let Err(err) = fs::write(&temp_path, json) {
        let _ = fs::remove_file(&temp_path);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(err.into());
    }
    Ok(())
}
