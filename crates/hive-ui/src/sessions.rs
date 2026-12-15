//! Session tabs, status badges and per-project grouping (T10).

use std::path::{Path, PathBuf};

use hive_core::SessionState;

/// Badge shown for a session in the list and tab strip (spec §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBadge {
    Created,
    Queued,
    Starting,
    Idle,
    Running,
    WaitingUser,
    Compacting,
    Done,
    Error,
    Stopped,
    Interrupted,
}

impl StatusBadge {
    /// Derives the display badge from a session state; `waiting_user` wins over `running`.
    pub fn from_state(_state: SessionState) -> Self {
        todo!("T10: derive the display badge from a session state")
    }
}

impl From<SessionState> for StatusBadge {
    fn from(state: SessionState) -> Self {
        Self::from_state(state)
    }
}

/// Aggregated status counts, matching the `counts` block of `status.json` (spec §11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusCounts {
    pub running: usize,
    pub waiting: usize,
    pub error: usize,
    pub queued: usize,
}

/// One open session tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTab {
    pub id: String,
    pub project_path: PathBuf,
    pub title: String,
    pub state: SessionState,
    pub badge: StatusBadge,
}

/// Open session tabs and the active selection.
#[derive(Debug, Clone, Default)]
pub struct SessionTabs;

impl SessionTabs {
    /// Creates an empty tab strip.
    pub fn new() -> Self {
        todo!("T10: create an empty tab strip")
    }

    /// Opens a tab for a session and makes it active.
    pub fn open(
        &mut self,
        _session_id: impl Into<String>,
        _project_path: impl Into<PathBuf>,
        _title: impl Into<String>,
    ) {
        todo!("T10: open a tab for a session and activate it")
    }

    /// Closes a tab and picks a new active tab if needed.
    pub fn close(&mut self, _id: &str) {
        todo!("T10: close a tab and pick a new active tab")
    }

    /// Open tabs in display order.
    pub fn tabs(&self) -> &[SessionTab] {
        todo!("T10: return the open tabs")
    }

    /// Active session id, if any tab is open.
    pub fn active(&self) -> Option<&str> {
        todo!("T10: return the active session id")
    }

    /// Switches the active tab.
    pub fn activate(&mut self, _id: &str) {
        todo!("T10: switch the active tab")
    }

    /// Updates the state and badge of one tab.
    pub fn apply_state(&mut self, _id: &str, _state: SessionState) {
        todo!("T10: update the state and badge of one tab")
    }

    /// Counts tabs by status badge category.
    pub fn counts(&self) -> StatusCounts {
        todo!("T10: count running, waiting, error and queued tabs")
    }
}

/// Sessions grouped by project; several sessions of one project can be alive at once.
#[derive(Debug, Clone, Default)]
pub struct ProjectSessions;

impl ProjectSessions {
    /// Creates an empty per-project session collection.
    pub fn new() -> Self {
        todo!("T10: create an empty per-project session collection")
    }

    /// Opens a session in its project group.
    pub fn open(
        &mut self,
        _session_id: impl Into<String>,
        _project_path: impl Into<PathBuf>,
        _title: impl Into<String>,
    ) {
        todo!("T10: open a session in its project group")
    }

    /// Sessions belonging to one project.
    pub fn sessions_for(&self, _project_path: &Path) -> &[SessionTab] {
        todo!("T10: return sessions belonging to one project")
    }

    /// Number of project groups with at least one session.
    pub fn project_count(&self) -> usize {
        todo!("T10: return the number of project groups")
    }
}
