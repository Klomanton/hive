//! Persisted GUI tab state: open session tabs in display order and the active tab.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Version of the persisted `ui-state.json` envelope.
pub const UI_STATE_VERSION: u32 = 1;
/// File name inside the hive state directory.
pub const UI_STATE_FILE: &str = "ui-state.json";

/// Path of `ui-state.json` inside a hive state directory.
pub fn path_in_state_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(UI_STATE_FILE)
}

/// Persisted tab strip state: open session ids in display order and the active session id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiState {
    pub tabs: Vec<String>,
    pub active: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct UiStateEnvelope {
    version: u32,
    #[serde(default)]
    tabs: Vec<String>,
    #[serde(default)]
    active: Option<String>,
}

/// Loads the persisted UI state, returning `None` when the file is missing, unreadable,
/// malformed, or written by a different schema version.
pub fn load(path: &Path) -> Option<UiState> {
    let bytes = std::fs::read(path).ok()?;
    let envelope: UiStateEnvelope = serde_json::from_slice(&bytes).ok()?;
    if envelope.version != UI_STATE_VERSION {
        return None;
    }
    Some(UiState {
        tabs: envelope.tabs,
        active: envelope.active,
    })
}

static UI_STATE_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomically writes `ui-state.json`; errors are ignored so persistence never interrupts the UI
/// or pollutes the status line.
pub fn save(path: &Path, state: &UiState) {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let envelope = UiStateEnvelope {
        version: UI_STATE_VERSION,
        tabs: state.tabs.clone(),
        active: state.active.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&envelope) else {
        return;
    };
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| UI_STATE_FILE.to_owned());
    let seq = UI_STATE_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path =
        path.with_file_name(format!(".{}.tmp-{}-{}", file_name, std::process::id(), seq));
    if std::fs::write(&temp_path, bytes).is_err() {
        let _ = std::fs::remove_file(&temp_path);
        return;
    }
    if std::fs::rename(&temp_path, path).is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(UI_STATE_FILE);
        (dir, path)
    }

    #[test]
    fn round_trip_preserves_tabs_and_active() {
        let (dir, path) = temp_path();
        let state = UiState {
            tabs: vec!["s2".to_owned(), "s1".to_owned()],
            active: Some("s1".to_owned()),
        };
        save(&path, &state);
        assert_eq!(load(&path), Some(state));
        let raw = std::fs::read_to_string(&path).expect("read ui-state");
        assert!(raw.contains(r#""version":1"#), "unexpected json: {raw}");
        assert!(
            raw.contains(r#""tabs":["s2","s1"]"#),
            "unexpected json: {raw}"
        );
        assert!(raw.contains(r#""active":"s1""#), "unexpected json: {raw}");
        let temp_files: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with('.'))
            .collect();
        assert!(temp_files.is_empty(), "temp leftovers: {temp_files:?}");
    }

    #[test]
    fn corrupt_json_returns_none() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, b"{not valid json").expect("write garbage");
        assert_eq!(load(&path), None);
    }

    #[test]
    fn wrong_version_returns_none() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, br#"{"version":99,"tabs":["s1"],"active":"s1"}"#)
            .expect("write future version");
        assert_eq!(load(&path), None);
    }

    #[test]
    fn save_leaves_no_temp_files() {
        let (dir, path) = temp_path();
        let state = UiState::default();
        save(&path, &state);
        save(&path, &state);
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![UI_STATE_FILE.to_owned()]);
        let raw = std::fs::read_to_string(&path).expect("read ui-state");
        assert_eq!(raw, r#"{"version":1,"tabs":[],"active":null}"#);
    }
}
