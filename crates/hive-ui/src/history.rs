//! History view model: session list, filters, search and opening past sessions (T11, spec §3
//! UC-7, §12).
//!
//! Red specification skeleton: the view model types are final, behavior is filled in by T11.

use hive_core::{SessionState, SessionSummary};

/// View model of the history page.
#[derive(Debug, Clone, Default)]
pub struct HistoryView {
    #[allow(dead_code)]
    sessions: Vec<SessionSummary>,
}

impl HistoryView {
    /// Builds the history view from session summaries loaded from `hive.db`.
    pub fn new(_sessions: Vec<SessionSummary>) -> Self {
        todo!("T11: build the history view from session summaries")
    }

    /// Restricts the visible entries to one project (`None` clears the project filter).
    pub fn filter_by_project(&mut self, _project: Option<&str>) {
        todo!("T11: filter history entries by project")
    }

    /// Restricts the visible entries to one session state (`None` clears the state filter).
    pub fn filter_by_state(&mut self, _state: Option<SessionState>) {
        todo!("T11: filter history entries by state")
    }

    /// Narrows entries to a case-insensitive substring over title, preset, model and id.
    pub fn search(&mut self, _query: &str) {
        todo!("T11: search history entries by title, preset, model and id")
    }

    /// History entries matching the current filters and search query.
    pub fn entries(&self) -> &[SessionSummary] {
        todo!("T11: return the filtered history entries")
    }

    /// Finds an entry by session id, e.g. to pass its `pi_session_file` to `sessions.resume`.
    pub fn open(&self, _session_id: &str) -> Option<&SessionSummary> {
        todo!("T11: find a history entry by session id")
    }

    /// English empty-state message shown when no history entries match.
    pub fn empty_text(&self) -> &'static str {
        todo!("T11: return the history empty-state text")
    }
}
