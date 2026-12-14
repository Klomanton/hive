//! XDG paths used by hive, see spec §8.1.
//!
//! Every path can be redirected with an environment variable so tests never touch the real
//! user directories: `HIVE_CONFIG_DIR`, `HIVE_DATA_DIR`, `HIVE_STATE_DIR`, `HIVE_RUNTIME_DIR`.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `~/.config/hive` (`$HIVE_CONFIG_DIR`, `$XDG_CONFIG_HOME/hive`).
    pub config_dir: PathBuf,
    /// `config_dir/config.toml`.
    pub config_file: PathBuf,
    /// `~/.local/share/hive` (`$HIVE_DATA_DIR`, `$XDG_DATA_HOME/hive`).
    pub data_dir: PathBuf,
    /// `data_dir/hive.db`.
    pub db_file: PathBuf,
    /// `data_dir/logs`.
    pub logs_dir: PathBuf,
    /// `~/.local/state/hive` (`$HIVE_STATE_DIR`, `$XDG_STATE_HOME/hive`).
    pub state_dir: PathBuf,
    /// `state_dir/status.json`, read by the bar widget.
    pub status_file: PathBuf,
    /// `$XDG_RUNTIME_DIR/hive` (`$HIVE_RUNTIME_DIR`).
    pub runtime_dir: PathBuf,
    /// `runtime_dir/hived.sock`.
    pub socket_file: PathBuf,
    /// `runtime_dir/hived.pid`.
    pub pid_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathsError {
    #[error("HOME is not set, cannot derive XDG paths")]
    MissingHome,
}

impl Paths {
    /// Resolves all hive paths. Environment overrides win over XDG variables.
    pub fn from_env() -> Result<Self, PathsError> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or(PathsError::MissingHome)?;

        let config_dir = override_dir("HIVE_CONFIG_DIR")
            .or_else(|| xdg_dir("XDG_CONFIG_HOME", &home).map(|p| p.join("hive")))
            .unwrap_or_else(|| home.join(".config").join("hive"));

        let data_dir = override_dir("HIVE_DATA_DIR")
            .or_else(|| xdg_dir("XDG_DATA_HOME", &home).map(|p| p.join("hive")))
            .unwrap_or_else(|| home.join(".local").join("share").join("hive"));

        let state_dir = override_dir("HIVE_STATE_DIR")
            .or_else(|| xdg_dir("XDG_STATE_HOME", &home).map(|p| p.join("hive")))
            .unwrap_or_else(|| home.join(".local").join("state").join("hive"));

        let state_dir_for_runtime = state_dir.clone();
        let runtime_dir = override_dir("HIVE_RUNTIME_DIR")
            .or_else(|| xdg_dir("XDG_RUNTIME_DIR", &home).map(|p| p.join("hive")))
            .unwrap_or_else(|| state_dir_for_runtime.join("run"));

        Ok(Self {
            config_file: config_dir.join("config.toml"),
            db_file: data_dir.join("hive.db"),
            logs_dir: data_dir.join("logs"),
            status_file: state_dir.join("status.json"),
            socket_file: runtime_dir.join("hived.sock"),
            pid_file: runtime_dir.join("hived.pid"),
            config_dir,
            data_dir,
            state_dir,
            runtime_dir,
        })
    }

    /// Returns `path` with a leading `~/` expanded against `$HOME`.
    pub fn expand_tilde(path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();
        let Some(rest) = path.to_str().and_then(|s| s.strip_prefix("~/")) else {
            return path.to_path_buf();
        };
        match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(rest),
            None => path.to_path_buf(),
        }
    }
}

fn override_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn xdg_dir(var: &str, home: &Path) -> Option<PathBuf> {
    let value = std::env::var_os(var).filter(|value| !value.is_empty())?;
    let path = PathBuf::from(value);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(home.join(path))
    }
}
