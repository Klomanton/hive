//! Shell terminal tabs (T21; spec §3 UC-9, §12).
//!
//! Terminal tabs are independent from agent sessions: opening, activating or
//! closing a tab never touches `SessionTabs`, `ProjectSessions` or daemon
//! session state.

use std::path::{Path, PathBuf};

/// Identifier of an open terminal tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalTabId(u64);

/// Placeholder for the terminal pane owned by a tab.
///
/// T21 wires this to `hive_term::TerminalPane`, which runs the shell in the
/// project directory and owns the PTY process group.
#[derive(Debug)]
pub struct TerminalPane {
    _private: (),
}

/// One open terminal tab, independent from agent session tabs.
#[derive(Debug)]
pub struct TerminalTab {
    pub id: TerminalTabId,
    pub project_path: PathBuf,
    pub title: String,
    /// Pane state placeholder, filled in by T21.
    pub pane: Option<TerminalPane>,
}

/// Open terminal tabs and the active selection.
#[derive(Debug)]
pub struct TerminalTabs {
    // T21 replaces this placeholder with the tab list, active id and id counter.
    _private: (),
}

impl Default for TerminalTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalTabs {
    /// Creates an empty terminal tab strip.
    pub fn new() -> Self {
        todo!("T21: create an empty terminal tab strip")
    }

    /// Opens a terminal tab for `project_path` and makes it active.
    ///
    /// Each call returns a fresh tab id, even for the same project.
    pub fn open(&mut self, _project_path: &Path, _title: &str) -> TerminalTabId {
        todo!("T21: open a terminal tab for the project and activate it")
    }

    /// Closes a tab, killing its pane; returns whether the tab existed.
    pub fn close(&mut self, _id: TerminalTabId) -> bool {
        todo!("T21: close a terminal tab and drop its pane")
    }

    /// Open terminal tabs in display order.
    pub fn tabs(&self) -> &[TerminalTab] {
        todo!("T21: return the open terminal tabs")
    }

    /// Active terminal tab id, if any.
    pub fn active(&self) -> Option<TerminalTabId> {
        todo!("T21: return the active terminal tab id")
    }

    /// Switches the active tab; unknown ids are ignored.
    pub fn activate(&mut self, _id: TerminalTabId) {
        todo!("T21: switch the active terminal tab")
    }

    /// Number of open terminal tabs.
    pub fn tab_count(&self) -> usize {
        todo!("T21: return the number of open terminal tabs")
    }

    /// Single-line English empty-state text when no tab is open; empty string
    /// while at least one tab exists.
    pub fn empty_text(&self) -> &'static str {
        todo!("T21: return the terminal empty-state text")
    }
}
