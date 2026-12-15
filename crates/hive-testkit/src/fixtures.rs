//! Paths to the shared fixtures and helpers to build pi session files.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Root of the fixture tree (`crates/hive-testkit/fixtures`).
pub fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// Path of a fixture relative to `fixtures/`.
pub fn fixture_path(relative: impl AsRef<Path>) -> PathBuf {
    fixtures_dir().join(relative)
}

/// Path of `fixtures/pi/<name>`; the `.jsonl` suffix is added when missing.
pub fn pi_fixture(name: &str) -> PathBuf {
    let file = if name.ends_with(".jsonl") {
        name.to_owned()
    } else {
        format!("{name}.jsonl")
    };
    fixture_path("pi").join(file)
}

/// Path of `fixtures/scenarios/<name>.json`.
pub fn scenario_path(name: &str) -> PathBuf {
    let file = if name.ends_with(".json") {
        name.to_owned()
    } else {
        format!("{name}.json")
    };
    fixture_path("scenarios").join(file)
}

/// Root of the workspace checkout.
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("hive-testkit crate is inside crates/")
        .to_path_buf()
}

/// Path of a file relative to the workspace root.
pub fn repo_path(relative: impl AsRef<Path>) -> PathBuf {
    repo_root().join(relative)
}

/// Path of `fixtures/modules/<name>`.
pub fn module_fixture(name: &str) -> PathBuf {
    fixture_path("modules").join(name)
}

/// Path of `fixtures/subs/<name>`.
pub fn subs_fixture(name: &str) -> PathBuf {
    fixture_path("subs").join(name)
}

/// Path of `fixtures/bar/<name>`.
pub fn bar_fixture(name: &str) -> PathBuf {
    fixture_path("bar").join(name)
}

/// Reads a JSONL fixture into non-empty lines.
pub fn read_lines(path: impl AsRef<Path>) -> std::io::Result<Vec<String>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

/// Fixed ISO timestamp used by generated session files.
pub const SESSION_TIMESTAMP: &str = "2026-12-14T00:00:00.000Z";

/// Writes a pi session file: a `type=session` version 3 header followed by message entries.
///
/// `messages` are `AgentMessage` values; each becomes a `type=message` entry with generated
/// `id`/`parentId` links, which is what `pi --session <file>` expects for a resume test.
pub fn write_session_file(
    path: impl AsRef<Path>,
    session_id: &str,
    cwd: &str,
    messages: &[Value],
) -> std::io::Result<()> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create(path)?;
    let header = json!({
        "type": "session",
        "version": 3,
        "id": session_id,
        "timestamp": SESSION_TIMESTAMP,
        "cwd": cwd,
    });
    writeln!(file, "{header}")?;

    let mut parent_id: Option<String> = None;
    for (index, message) in messages.iter().enumerate() {
        let entry_id = format!("{session_id}-{index:04}");
        let entry = json!({
            "type": "message",
            "id": entry_id,
            "parentId": parent_id,
            "timestamp": SESSION_TIMESTAMP,
            "message": message,
        });
        writeln!(file, "{entry}")?;
        parent_id = Some(entry_id);
    }
    file.flush()
}
