//! Projects view model: scanning project roots and the project list (T8).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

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
pub struct ProjectList {
    entries: Vec<ProjectEntry>,
}

impl ProjectList {
    /// Builds the project list from explicit entries, sorted and deduplicated by path.
    pub fn from_entries(entries: impl IntoIterator<Item = ProjectEntry>) -> Self {
        let mut entries: Vec<ProjectEntry> = entries.into_iter().collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        entries.dedup_by(|a, b| a.path == b.path);
        Self { entries }
    }

    /// Scans every root in `config.general.project_roots`.
    ///
    /// Leading `~` is expanded from `HOME` when present; a directory is a project when it
    /// directly contains a `.git` entry.
    pub fn scan(config: &Config) -> Self {
        let mut entries = Vec::new();
        for root in &config.general.project_roots {
            let root = expand_tilde(root);
            let Ok(read_dir) = fs::read_dir(&root) else {
                continue;
            };
            for child in read_dir.flatten() {
                let path = child.path();
                if !path.is_dir() || !path.join(".git").exists() {
                    continue;
                }
                let name = child.file_name().to_string_lossy().into_owned();
                entries.push(ProjectEntry {
                    path,
                    name,
                    valid: true,
                    last_used_at: None,
                });
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        entries.dedup_by(|a, b| a.path == b.path);
        Self { entries }
    }

    /// Project entries in the order they should be displayed.
    pub fn entries(&self) -> &[ProjectEntry] {
        &self.entries
    }

    /// True when a project with `path` is listed.
    pub fn contains(&self, path: &Path) -> bool {
        self.entries.iter().any(|entry| entry.path == path)
    }

    /// Adds a project path; the entry is marked invalid when the directory does not exist.
    pub fn add(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        if self.entries.iter().any(|entry| entry.path == path) {
            return;
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let valid = path.is_dir();
        self.entries.push(ProjectEntry {
            path,
            name,
            valid,
            last_used_at: None,
        });
        self.entries.sort_by(|a, b| a.path.cmp(&b.path));
    }

    /// Removes a project path from the in-memory list.
    pub fn remove(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.entries.retain(|entry| entry.path != path);
    }
}

pub(crate) fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home);
        }
        return PathBuf::from(raw);
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}
