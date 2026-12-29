//! Session tabs, status badges and per-project grouping (T10).

use std::collections::BTreeMap;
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
    pub fn from_state(state: SessionState) -> Self {
        match state {
            SessionState::Created => Self::Created,
            SessionState::Queued => Self::Queued,
            SessionState::Starting => Self::Starting,
            SessionState::Idle => Self::Idle,
            SessionState::Running => Self::Running,
            SessionState::WaitingUser => Self::WaitingUser,
            SessionState::Compacting => Self::Compacting,
            SessionState::Done => Self::Done,
            SessionState::Error => Self::Error,
            SessionState::Stopped => Self::Stopped,
            SessionState::Interrupted => Self::Interrupted,
        }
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
pub struct SessionTabs {
    tabs: Vec<SessionTab>,
    active: Option<String>,
}

impl SessionTabs {
    /// Creates an empty tab strip.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a tab for a session and makes it active.
    pub fn open(
        &mut self,
        session_id: impl Into<String>,
        project_path: impl Into<PathBuf>,
        title: impl Into<String>,
    ) {
        let session_id = session_id.into();
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == session_id) {
            let tab = &mut self.tabs[index];
            tab.project_path = project_path.into();
            tab.title = title.into();
            self.active = Some(session_id);
            return;
        }
        self.tabs.push(SessionTab {
            id: session_id.clone(),
            project_path: project_path.into(),
            title: title.into(),
            state: SessionState::Created,
            badge: StatusBadge::Created,
        });
        self.active = Some(session_id);
    }

    /// Closes a tab and picks a new active tab if needed.
    pub fn close(&mut self, id: &str) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let was_active = self.active.as_deref() == Some(id);
        self.tabs.remove(index);
        if was_active {
            if self.tabs.is_empty() {
                self.active = None;
            } else {
                let next = index.min(self.tabs.len() - 1);
                self.active = Some(self.tabs[next].id.clone());
            }
        }
    }

    /// Open tabs in display order.
    pub fn tabs(&self) -> &[SessionTab] {
        &self.tabs
    }

    /// Active session id, if any tab is open.
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// Switches the active tab.
    pub fn activate(&mut self, id: &str) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            self.active = Some(id.to_owned());
        }
    }

    /// Reorders tabs so ids present in `order` come first in that sequence, with remaining tabs
    /// kept after them in their current relative order. Does not change the active tab.
    pub fn reorder(&mut self, order: &[String]) {
        let mut remaining = std::mem::take(&mut self.tabs);
        let mut ordered = Vec::with_capacity(remaining.len());
        for id in order {
            if let Some(index) = remaining.iter().position(|tab| &tab.id == id) {
                ordered.push(remaining.remove(index));
            }
        }
        ordered.extend(remaining);
        self.tabs = ordered;
    }

    /// Updates the state and badge of one tab.
    pub fn apply_state(&mut self, id: &str, state: SessionState) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.state = state;
            tab.badge = StatusBadge::from_state(state);
        }
    }

    /// Counts tabs by status badge category.
    pub fn counts(&self) -> StatusCounts {
        let mut counts = StatusCounts::default();
        for tab in &self.tabs {
            match tab.badge {
                // Compaction is a flag on top of a running session (spec §7).
                StatusBadge::Running | StatusBadge::Compacting => counts.running += 1,
                StatusBadge::WaitingUser => counts.waiting += 1,
                StatusBadge::Error => counts.error += 1,
                StatusBadge::Queued => counts.queued += 1,
                StatusBadge::Created
                | StatusBadge::Starting
                | StatusBadge::Idle
                | StatusBadge::Done
                | StatusBadge::Stopped
                | StatusBadge::Interrupted => {}
            }
        }
        counts
    }
}

/// Sessions grouped by project; several sessions of one project can be alive at once.
#[derive(Debug, Clone, Default)]
pub struct ProjectSessions {
    groups: BTreeMap<PathBuf, Vec<SessionTab>>,
}

impl ProjectSessions {
    /// Creates an empty per-project session collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a session in its project group.
    pub fn open(
        &mut self,
        session_id: impl Into<String>,
        project_path: impl Into<PathBuf>,
        title: impl Into<String>,
    ) {
        let session_id = session_id.into();
        let project_path = project_path.into();
        let title = title.into();

        if let Some(old_path) = self.groups.iter().find_map(|(path, tabs)| {
            tabs.iter()
                .any(|tab| tab.id == session_id)
                .then(|| path.clone())
        }) {
            if old_path == project_path {
                if let Some(tab) = self
                    .groups
                    .get_mut(&project_path)
                    .and_then(|tabs| tabs.iter_mut().find(|tab| tab.id == session_id))
                {
                    tab.title = title;
                }
                return;
            }
            if let Some(tabs) = self.groups.get_mut(&old_path) {
                tabs.retain(|tab| tab.id != session_id);
            }
            if self.groups.get(&old_path).is_some_and(Vec::is_empty) {
                self.groups.remove(&old_path);
            }
        }

        self.groups
            .entry(project_path.clone())
            .or_default()
            .push(SessionTab {
                id: session_id,
                project_path,
                title,
                state: SessionState::Created,
                badge: StatusBadge::Created,
            });
    }

    /// Sessions belonging to one project.
    pub fn sessions_for(&self, project_path: &Path) -> &[SessionTab] {
        self.groups
            .get(project_path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Number of project groups with at least one session.
    pub fn project_count(&self) -> usize {
        self.groups.len()
    }
}

impl ProjectSessions {
    /// Removes a closed session from its project group.
    pub fn close(&mut self, id: &str) {
        for tabs in self.groups.values_mut() {
            tabs.retain(|tab| tab.id != id);
        }
        self.groups.retain(|_, tabs| !tabs.is_empty());
    }

    /// Updates the state and badge of one session in its project group.
    pub fn apply_state(&mut self, id: &str, state: SessionState) {
        for tabs in self.groups.values_mut() {
            if let Some(tab) = tabs.iter_mut().find(|tab| tab.id == id) {
                tab.state = state;
                tab.badge = StatusBadge::from_state(state);
                return;
            }
        }
    }

    /// Project groups with their sessions, ordered by project path.
    pub fn groups(&self) -> impl Iterator<Item = (&PathBuf, &[SessionTab])> {
        self.groups
            .iter()
            .map(|(path, tabs)| (path, tabs.as_slice()))
    }
}
