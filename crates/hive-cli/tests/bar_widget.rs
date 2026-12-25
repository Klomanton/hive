//! Specification skeletons + green contract tests for the Omarchy bar widget (T22, spec §11).
//!
//! Contract pins for the plugin skeleton: `contrib/omarchy/plugins/<user>.hive/` with a manifest
//! (`manifest.json` or `manifest.qml`) and `BarWidget.qml`. The QML reads `status.json`, focuses
//! sessions through `hive-cli focus <session_id>` and hides itself when the daemon is absent.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use hive_testkit::{fixture_path, repo_path};
use serde_json::Value;

/// Locates the single `contrib/omarchy/plugins/<user>.hive` plugin directory.
fn plugin_dir() -> PathBuf {
    let root = repo_path("contrib/omarchy/plugins");
    let entries = std::fs::read_dir(&root)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", root.display()));
    let mut dirs: Vec<PathBuf> = entries
        .map(|entry| entry.expect("read plugin entry").path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".hive"))
        })
        .collect();
    dirs.sort();
    assert_eq!(
        dirs.len(),
        1,
        "expected exactly one contrib/omarchy/plugins/<user>.hive directory, found {dirs:?}"
    );
    dirs.remove(0)
}

fn read_plugin_file(name: &str) -> String {
    let path = plugin_dir().join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
}

/// The fixture shape is the wire contract between the daemon and the bar widget, see spec §11.
/// This check is green before T22 so the shared fixture stays valid.
#[test]
fn bar_status_fixture_has_fields_the_widget_needs() {
    let path = fixture_path("bar/status.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    let status: Value = serde_json::from_str(&raw).expect("bar status fixture is valid JSON");

    assert!(
        status["counts"]["running"].is_number(),
        "counts.running must be a number"
    );
    assert!(
        status["counts"]["waiting"].is_number(),
        "counts.waiting must be a number"
    );
    assert!(
        status["daemon"]["pid"].is_number(),
        "daemon.pid must be a number"
    );

    let sessions = status["sessions"]
        .as_array()
        .expect("sessions must be an array");
    assert!(!sessions.is_empty(), "sessions must not be empty");
    for session in sessions {
        assert!(session["id"].is_string(), "session.id must be a string");
        assert!(
            session["state"].is_string(),
            "session.state must be a string"
        );
        assert!(
            session["since"].is_number(),
            "session.since must be a number"
        );
    }
}

#[test]
fn bar_widget_plugin_dir_and_manifest_exist() {
    let dir = plugin_dir();
    let manifest_json = dir.join("manifest.json");
    let manifest_qml = dir.join("manifest.qml");
    let manifest_path = if manifest_json.is_file() {
        manifest_json
    } else if manifest_qml.is_file() {
        manifest_qml
    } else {
        panic!(
            "expected manifest.json or manifest.qml in {}",
            dir.display()
        );
    };
    let manifest = std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", manifest_path.display()));
    let lower = manifest.to_lowercase();
    assert!(
        lower.contains("id") || lower.contains("name"),
        "manifest must reference the widget id or name"
    );
    assert!(
        lower.contains("entry"),
        "manifest must declare the widget entry point"
    );
    assert!(
        manifest.contains("BarWidget.qml"),
        "manifest entry must reference BarWidget.qml"
    );
    assert!(
        dir.join("BarWidget.qml").is_file(),
        "BarWidget.qml must exist next to the manifest"
    );
}

#[test]
fn bar_widget_qml_reads_status_and_focuses_session() {
    let qml = read_plugin_file("BarWidget.qml");
    let lower = qml.to_lowercase();
    assert!(
        qml.contains("status.json") || lower.contains("status_file"),
        "BarWidget.qml must reference status.json or the bar.status_file config key"
    );
    assert!(
        lower.contains("hive-cli"),
        "BarWidget.qml click handler must invoke hive-cli"
    );
    assert!(
        lower.contains("focus"),
        "BarWidget.qml must call hive-cli focus <session_id>"
    );
    assert!(
        lower.contains("session"),
        "BarWidget.qml must pass the session id to hive-cli focus"
    );
}

#[test]
fn bar_widget_hides_when_daemon_is_absent() {
    let qml = read_plugin_file("BarWidget.qml");
    let lower = qml.to_lowercase();
    assert!(
        lower.contains("daemon"),
        "BarWidget.qml visibility logic must check the daemon/status state"
    );
    assert!(
        lower.contains("visible") || lower.contains("hidden"),
        "BarWidget.qml must hide the widget when the daemon is absent"
    );
}

#[test]
fn bar_widget_passes_omarchy_look_plugin_check() {
    let dir = plugin_dir();
    match Command::new("omarchy")
        .args(["agent", "look", "plugin"])
        .arg(&dir)
        .output()
    {
        Ok(output) => assert!(
            output.status.success(),
            "omarchy agent look plugin failed for {}: {}\n{}",
            dir.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            eprintln!("omarchy not in PATH; skipping `omarchy agent look plugin` check");
        }
        Err(err) => panic!("failed to spawn omarchy: {err}"),
    }
}

/// T22 review finding: hostile status.json content must not produce QML errors in the preview,
/// and the plugin must sanitise markup before the shared tooltip sink and shell command allowlist.
#[test]
fn bar_widget_handles_hostile_status_without_qml_errors() {
    let dir = plugin_dir();
    let qml = read_plugin_file("BarWidget.qml");
    assert!(
        qml.contains("function cleanText(")
            && qml.contains("root.cleanText(session.title")
            && qml.contains("root.cleanText(session.project"),
        "BarWidget.qml must neutralise session text before the shared tooltip sink"
    );
    assert!(
        qml.contains("Text.PlainText") || !qml.contains("Text {"),
        "BarWidget.qml must not bind untrusted text to an AutoText sink"
    );
    assert!(
        qml.matches("/^[A-Za-z0-9._-]+$/").count() >= 2,
        "session ids must be checked against the allowlist in validSession and before hive-cli focus"
    );
    assert!(
        !qml.contains("Text.AutoText"),
        "BarWidget.qml must not use Text.AutoText for status data"
    );

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_secs();
    let long = "A".repeat(4096);
    let hostile_title = format!("<img src=\"https://example.invalid/x\">\u{0}\u{1b}[31m{long}");
    let mut sessions = vec![
        serde_json::json!({
            "id": "s-valid-1",
            "project": "<img src=\"https://example.invalid/project\">",
            "title": hostile_title,
            "state": "not_a_real_state",
            "since": now,
        }),
        serde_json::json!({
            "id": "<img src=\"https://example.invalid/x\">",
            "project": "hive",
            "title": "bad id must be filtered",
            "state": "waiting_user",
            "since": now,
        }),
    ];
    for index in 0..12 {
        sessions.push(serde_json::json!({
            "id": format!("s-more-{index}"),
            "project": format!("project-{index}"),
            "title": format!("session {index}"),
            "state": "running",
            "since": now,
        }));
    }
    let status = serde_json::json!({
        "updated_at": now,
        "daemon": {"pid": 4242, "version": "0.1.0"},
        "counts": {"running": 12, "waiting": 1, "error": 0, "queued": 0},
        "sessions": sessions,
        "subs": {"active": null, "fallback": null, "checked_at": 0},
    });
    let temp = tempfile::tempdir().expect("status tempdir");
    let status_path = temp.path().join("status.json");
    fs::write(
        &status_path,
        serde_json::to_vec(&status).expect("serialize hostile status"),
    )
    .expect("write hostile status.json");

    match Command::new("omarchy")
        .args(["agent", "look", "plugin"])
        .arg(&dir)
        .arg("--set")
        .arg(format!("statusFile={}", status_path.display()))
        .output()
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let combined = format!("{stdout}\n{stderr}");
            assert!(
                output.status.success(),
                "omarchy agent look plugin failed for hostile status.json: {combined}"
            );
            let lower = combined.to_lowercase();
            for needle in [
                "preview_error",
                "typeerror",
                "referenceerror",
                "qml error",
                "problems:",
                "error:",
                "warning:",
            ] {
                assert!(
                    !lower.contains(needle),
                    "omarchy reported `{needle}` for hostile status.json: {combined}"
                );
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            eprintln!("omarchy not in PATH; skipping hostile status preview check");
        }
        Err(err) => panic!("failed to spawn omarchy: {err}"),
    }
}
