//! Process-wide environment sandbox for tests that resolve hive's XDG paths.
//!
//! `SandboxEnv` points `HIVE_CONFIG_DIR`, `HIVE_DATA_DIR`, `HIVE_STATE_DIR` and
//! `HIVE_RUNTIME_DIR` at a temporary directory, isolates `HOME` and the XDG variables from the
//! real user environment, and holds a process-wide mutex for as long as the guard lives, so tests
//! in the same binary serialize environment mutation and restore the previous values on drop.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Temporary XDG sandbox with all four hive directory overrides applied.
pub struct SandboxEnv {
    _guard: MutexGuard<'static, ()>,
    _dir: TempDir,
    saved: Vec<(&'static str, Option<OsString>)>,
    root: PathBuf,
}

impl SandboxEnv {
    /// Creates a temp sandbox with `config`, `data`, `state` and `run` subdirectories, sets the
    /// four `HIVE_*_DIR` variables plus `HOME`/XDG isolation, and locks environment mutation
    /// until drop.
    pub fn new() -> Self {
        let guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().expect("create sandbox tempdir");
        let root = dir.path().to_path_buf();
        for subdir in ["config", "data", "state", "run"] {
            fs::create_dir_all(root.join(subdir)).expect("create sandbox subdir");
        }
        let values = [
            ("HIVE_CONFIG_DIR", root.join("config")),
            ("HIVE_DATA_DIR", root.join("data")),
            ("HIVE_STATE_DIR", root.join("state")),
            ("HIVE_RUNTIME_DIR", root.join("run")),
            ("HOME", root.clone()),
            ("XDG_CONFIG_HOME", root.join("config")),
            ("XDG_DATA_HOME", root.join("data")),
            ("XDG_STATE_HOME", root.join("state")),
            ("XDG_RUNTIME_DIR", root.join("run")),
        ];
        let mut saved = Vec::with_capacity(values.len());
        for (key, value) in values {
            saved.push((key, std::env::var_os(key)));
            std::env::set_var(key, value);
        }
        Self {
            _guard: guard,
            _dir: dir,
            saved,
            root,
        }
    }

    /// Root directory containing the four sandbox subdirectories.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `HIVE_CONFIG_DIR` sandbox path.
    pub fn config_dir(&self) -> PathBuf {
        self.root.join("config")
    }

    /// `HIVE_DATA_DIR` sandbox path.
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    /// `HIVE_STATE_DIR` sandbox path.
    pub fn state_dir(&self) -> PathBuf {
        self.root.join("state")
    }

    /// `HIVE_RUNTIME_DIR` sandbox path.
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("run")
    }

    /// Default daemon socket inside the sandbox runtime directory.
    pub fn socket_file(&self) -> PathBuf {
        self.runtime_dir().join("hived.sock")
    }

    /// Default daemon database inside the sandbox data directory.
    pub fn db_file(&self) -> PathBuf {
        self.data_dir().join("hive.db")
    }
}

impl Default for SandboxEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SandboxEnv {
    fn drop(&mut self) {
        for (key, value) in self.saved.drain(..) {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}
