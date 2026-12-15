//! Projects view model: scanning project roots and the project list (T8).

use std::path::PathBuf;

use hive_core::Config;

/// One project shown in the left panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEntry {
    pub path: PathBuf,
    pub name: String,
    pub valid: bool,
    pub last_used_at: Option<i64>,
}

/// Projects available to the UI.
#[derive(Debug, Clone, Default)]
pub struct ProjectList;

impl ProjectList {
    /// Scans every root in `config.general.project_roots`.
    ///
    /// Leading `~` is expanded from `HOME` when present; a directory is a project when it
    /// directly contains a `.git` entry.
    pub fn scan(_config: &Config) -> Self {
        todo!("T8: scan project roots, expand `~`, and detect `.git` entries")
    }

    /// Project entries in the order they should be displayed.
    pub fn entries(&self) -> &[ProjectEntry] {
        todo!("T8: return the scanned or manually added project entries")
    }

    /// Adds a project path; the entry is marked invalid when the directory does not exist.
    pub fn add(&mut self, _path: impl Into<PathBuf>) {
        todo!("T8: add a project path and mark it invalid when the directory is missing")
    }

    /// Removes a project path from the in-memory list.
    pub fn remove(&mut self, _path: impl Into<PathBuf>) {
        todo!("T8: remove a project path from the in-memory list")
    }
}
