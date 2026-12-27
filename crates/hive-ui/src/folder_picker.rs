//! Interactive folder browser view model for the "Add project" overlay.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use hive_core::Config;

use crate::i18n;
use crate::projects::expand_tilde;

/// One subdirectory row shown in the folder picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_git_repo: bool,
}

/// Interactive folder browser state used by the "Add project" overlay.
#[derive(Debug, Clone)]
pub struct FolderPicker {
    current_dir: PathBuf,
    entries: Vec<FolderEntry>,
    path_input: String,
    error: Option<String>,
}

impl FolderPicker {
    /// Opens a picker at `start` (tilde-expanded) when it is an existing directory,
    /// otherwise at `$HOME` when it is a directory, otherwise at `/`.
    pub fn open(start: impl Into<PathBuf>) -> Self {
        let start = start.into();
        let raw = start.to_string_lossy();
        let expanded = expand_tilde(raw.trim());
        let chosen = if expanded.is_dir() {
            expanded
        } else if let Some(home) = home_dir() {
            if home.is_dir() {
                home
            } else {
                PathBuf::from("/")
            }
        } else {
            PathBuf::from("/")
        };
        let path_input = chosen.display().to_string();
        let mut picker = Self {
            current_dir: chosen,
            entries: Vec::new(),
            path_input,
            error: None,
        };
        picker.refresh();
        picker
    }

    /// Picks a sensible starting directory: the first existing configured project root,
    /// else the selected project when it is a directory, else `$HOME` or `/`.
    pub fn default_start_dir(config: &Config, selected_project: Option<&Path>) -> PathBuf {
        for root in &config.general.project_roots {
            let expanded = expand_tilde(root.trim());
            if expanded.is_dir() {
                return expanded;
            }
        }
        if let Some(project) = selected_project {
            if project.is_dir() {
                return project.to_path_buf();
            }
        }
        if let Some(home) = home_dir() {
            if home.is_dir() {
                return home;
            }
        }
        PathBuf::from("/")
    }

    /// Navigates to `path` when it is a readable directory.
    ///
    /// A path that is not a directory leaves the current state untouched and sets an error;
    /// an unreadable directory sets an error and clears the listed entries.
    pub fn navigate(&mut self, path: &Path) {
        let raw = path.to_string_lossy();
        let expanded = expand_tilde(raw.trim());
        let display = expanded.display().to_string();
        if !expanded.is_dir() {
            self.error = Some(format!("{}: {}", i18n::folder_not_directory(), display));
            return;
        }
        let read_dir = match fs::read_dir(&expanded) {
            Ok(read_dir) => read_dir,
            Err(_) => {
                self.error = Some(format!("{}: {}", i18n::folder_read_failed(), display));
                self.entries.clear();
                return;
            }
        };
        let canonical = fs::canonicalize(&expanded).unwrap_or(expanded);
        self.current_dir = canonical.clone();
        self.path_input = canonical.display().to_string();
        self.error = None;
        self.entries = collect_entries(&canonical, read_dir);
    }

    /// Navigates to a raw path string (e.g. the path field submitted with Enter).
    pub fn navigate_input(&mut self, raw: &str) {
        self.navigate(Path::new(raw));
    }

    /// Navigates to the parent of the current directory; does nothing at the root.
    pub fn up(&mut self) {
        let Some(parent) = self.current_dir.parent().map(Path::to_path_buf) else {
            return;
        };
        if parent.as_os_str().is_empty() {
            return;
        }
        self.navigate(&parent);
    }

    /// Re-reads the subdirectories of the current directory.
    pub fn refresh(&mut self) {
        let display = self.current_dir.display().to_string();
        match fs::read_dir(&self.current_dir) {
            Ok(read_dir) => {
                self.entries = collect_entries(&self.current_dir, read_dir);
                self.error = None;
            }
            Err(_) => {
                self.error = Some(format!("{}: {}", i18n::folder_read_failed(), display));
                self.entries.clear();
            }
        }
    }

    /// Stores typed path text without navigating.
    pub fn set_path_input(&mut self, value: String) {
        self.path_input = value;
    }

    /// Navigates to the stored path input.
    pub fn submit_path_input(&mut self) {
        let value = self.path_input.clone();
        self.navigate(Path::new(&value));
    }

    /// Current directory shown by the picker.
    pub fn current_dir(&self) -> &Path {
        &self.current_dir
    }

    /// Text currently held by the path input.
    pub fn path_input(&self) -> &str {
        &self.path_input
    }

    /// Subdirectories of the current directory in display order.
    pub fn entries(&self) -> &[FolderEntry] {
        &self.entries
    }

    /// Most recent error message, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

fn collect_entries(current_dir: &Path, read_dir: fs::ReadDir) -> Vec<FolderEntry> {
    let mut entries = Vec::new();
    for child in read_dir.flatten() {
        let file_name = child.file_name();
        let name = file_name.to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = current_dir.join(&file_name);
        if !path.is_dir() {
            continue;
        }
        let is_git_repo = path.join(".git").exists();
        entries.push(FolderEntry {
            path,
            name,
            is_git_repo,
        });
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}
