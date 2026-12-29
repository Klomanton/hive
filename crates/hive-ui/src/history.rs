//! History view model: session list, filters, search and opening past sessions (T11, spec §3
//! UC-7, §12).

use std::path::Path;

use hive_core::{SessionState, SessionSummary};

/// View model of the history page.
#[derive(Debug, Clone, Default)]
pub struct HistoryView {
    sessions: Vec<SessionSummary>,
    visible: Vec<SessionSummary>,
    project_filter: Option<String>,
    state_filter: Option<SessionState>,
    search_query: String,
}

impl HistoryView {
    /// Builds the history view from session summaries loaded from `hive.db`.
    pub fn new(mut sessions: Vec<SessionSummary>) -> Self {
        sort_sessions(&mut sessions);
        let mut view = Self {
            sessions,
            ..Self::default()
        };
        view.refresh();
        view
    }

    /// Restricts the visible entries to one project (`None` clears the project filter).
    pub fn filter_by_project(&mut self, project: Option<&str>) {
        self.project_filter = project.map(str::to_owned);
        self.refresh();
    }

    /// Restricts the visible entries to one session state (`None` clears the state filter).
    pub fn filter_by_state(&mut self, state: Option<SessionState>) {
        self.state_filter = state;
        self.refresh();
    }

    /// Inserts or replaces a session summary and re-applies the active filters and search.
    ///
    /// Keeps the store order (`updated_at DESC, id ASC`) that [`HistoryView::new`] receives.
    pub fn upsert(&mut self, session: SessionSummary) {
        if let Some(existing) = self
            .sessions
            .iter_mut()
            .find(|entry| entry.id.as_str() == session.id.as_str())
        {
            *existing = session;
        } else {
            self.sessions.push(session);
        }
        sort_sessions(&mut self.sessions);
        self.refresh();
    }

    /// Narrows entries to a case-insensitive substring over title, preset, model and id.
    pub fn search(&mut self, query: &str) {
        self.search_query = query.to_owned();
        self.refresh();
    }

    /// History entries matching the current filters and search query.
    pub fn entries(&self) -> &[SessionSummary] {
        &self.visible
    }

    /// All session summaries loaded into the view, before filters and search.
    pub fn sessions(&self) -> &[SessionSummary] {
        &self.sessions
    }

    /// Current search query.
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Current project filter, if any.
    pub fn project_filter(&self) -> Option<&str> {
        self.project_filter.as_deref()
    }

    /// Current state filter, if any.
    pub fn state_filter(&self) -> Option<SessionState> {
        self.state_filter
    }

    /// Finds an entry by session id, e.g. to pass its `pi_session_file` to `sessions.resume`.
    pub fn open(&self, session_id: &str) -> Option<&SessionSummary> {
        self.sessions
            .iter()
            .find(|session| session.id.as_str() == session_id)
    }

    /// Localized empty-state message shown when no history entries match.
    pub fn empty_text(&self) -> &'static str {
        crate::i18n::history_empty()
    }

    fn refresh(&mut self) {
        let query = self.search_query.to_lowercase();
        let project = self.project_filter.as_deref();
        let state = self.state_filter;
        self.visible = self
            .sessions
            .iter()
            .filter(|session| {
                project.is_none_or(|project| session.project_path == Path::new(project))
            })
            .filter(|session| state.is_none_or(|state| session.state == state))
            .filter(|session| {
                query.is_empty()
                    || session
                        .title
                        .as_deref()
                        .is_some_and(|title| title.to_lowercase().contains(&query))
                    || session
                        .preset
                        .as_deref()
                        .is_some_and(|preset| preset.to_lowercase().contains(&query))
                    || session
                        .model
                        .as_deref()
                        .is_some_and(|model| model.to_lowercase().contains(&query))
                    || session.id.as_str().to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
    }
}

/// Sorts session summaries the same way `hive-store` lists them: `updated_at DESC, id ASC`.
fn sort_sessions(sessions: &mut [SessionSummary]) {
    sessions.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
}
