use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

struct Sandbox {
    _dir: TempDir,
    runtime: PathBuf,
    data: PathBuf,
    state: PathBuf,
    config: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        Self {
            runtime: root.join("run"),
            data: root.join("data"),
            state: root.join("state"),
            config: root.join("config"),
            _dir: dir,
        }
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_hive-cli"))
            .args(args)
            .env("HIVE_RUNTIME_DIR", &self.runtime)
            .env("HIVE_DATA_DIR", &self.data)
            .env("HIVE_STATE_DIR", &self.state)
            .env("HIVE_CONFIG_DIR", &self.config)
            .output()
            .expect("run hive-cli")
    }

    fn socket(&self) -> PathBuf {
        self.runtime.join("hived.sock")
    }
}

fn hived_binary() -> Option<PathBuf> {
    let cli = Path::new(env!("CARGO_BIN_EXE_hive-cli"));
    let sibling = cli.parent()?.join("hived");
    sibling.is_file().then_some(sibling)
}

#[test]
fn version_and_help_exit_with_zero() {
    let version = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("--version")
        .output()
        .expect("run hive-cli");
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));

    let help = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("--help")
        .output()
        .expect("run hive-cli");
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("usage: hive-cli"));
    assert!(stdout.contains("events"));
}

#[test]
fn unknown_command_exits_with_code_two() {
    let output = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("nope")
        .output()
        .expect("run hive-cli");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown command"));
}

#[test]
fn status_json_reports_daemon_not_running() {
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&["status", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json: Value =
        serde_json::from_slice(&output.stdout).expect("status --json must print valid JSON");
    assert_eq!(json["daemon"]["running"], false);
    assert_eq!(json["sessions"]["total"], 0);
    assert_eq!(json["projects"], 0);
}

/// T7: whole lifecycle from bash — `up`, `status --json`, `projects`, `down`.
#[test]
fn up_status_down_lifecycle() {
    let Some(hived) = hived_binary() else {
        eprintln!("skipping: hived binary is not built next to hive-cli");
        return;
    };
    let sandbox = Sandbox::new();
    let cli = env!("CARGO_BIN_EXE_hive-cli");

    let up = Command::new(cli)
        .arg("up")
        .env("HIVE_RUNTIME_DIR", &sandbox.runtime)
        .env("HIVE_DATA_DIR", &sandbox.data)
        .env("HIVE_STATE_DIR", &sandbox.state)
        .env("HIVE_CONFIG_DIR", &sandbox.config)
        .env("HIVE_HIVED_BIN", &hived)
        .output()
        .expect("up");
    assert!(
        up.status.success(),
        "up failed: {}",
        String::from_utf8_lossy(&up.stderr)
    );
    assert!(sandbox.socket().exists(), "socket was not created");

    let status = sandbox.cli(&["status", "--json"]);
    assert!(
        status.status.success(),
        "status failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let json: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_eq!(json["daemon"]["running"], true);
    assert_eq!(json["daemon"]["protocol"], 1);
    assert!(json["daemon"]["version"].as_str().is_some());

    let projects = sandbox.cli(&["projects", "--json"]);
    assert!(projects.status.success());
    let list: Value = serde_json::from_slice(&projects.stdout).expect("projects JSON");
    assert!(list.is_array());

    let sessions = sandbox.cli(&["sessions"]);
    assert!(sessions.status.success());

    let down = sandbox.cli(&["down"]);
    assert!(
        down.status.success(),
        "down failed: {}",
        String::from_utf8_lossy(&down.stderr)
    );
    assert!(!sandbox.socket().exists(), "socket must be removed");

    let status = sandbox.cli(&["status", "--json"]);
    assert_eq!(status.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_eq!(json["daemon"]["running"], false);
}

#[test]
fn send_without_daemon_fails_with_code_one() {
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&["send", "nope", "hello"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not running"));
}
