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

// -- appended tests -------------------------------------------------------------------------

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Starts a daemon configured to spawn fake-pi with the `basic_run` scenario. Returns `None`
/// when the helper binaries are not built next to the CLI, matching the existing skip pattern.
fn start_fake_pi_daemon(sandbox: &Sandbox) -> Option<()> {
    let hived = hived_binary()?;
    let fake_pi = hive_testkit::binary_path().ok()?;
    let scenario = hive_testkit::scenario_path("basic_run");
    std::fs::create_dir_all(&sandbox.config).expect("create config dir");
    std::fs::write(
        sandbox.config.join("config.toml"),
        format!(
            "[pi]\nbinary = \"{}\"\nextra_args = [\"--scenario\", \"{}\"]\n",
            fake_pi.display(),
            scenario.display()
        ),
    )
    .expect("write config");

    let up = Command::new(env!("CARGO_BIN_EXE_hive-cli"))
        .arg("up")
        .env("HIVE_RUNTIME_DIR", &sandbox.runtime)
        .env("HIVE_DATA_DIR", &sandbox.data)
        .env("HIVE_STATE_DIR", &sandbox.state)
        .env("HIVE_CONFIG_DIR", &sandbox.config)
        .env("HIVE_HIVED_BIN", &hived)
        .output()
        .expect("run hive-cli up");
    assert!(
        up.status.success(),
        "up failed: {}",
        String::from_utf8_lossy(&up.stderr)
    );
    assert!(sandbox.socket().exists(), "socket was not created");
    Some(())
}

fn admin_request(socket: &Path, method: &str, params: Value) -> Value {
    use hive_ipc::{decode_line, encode_line, HelloParams, Request, Response, PROTOCOL_VERSION};

    let stream = UnixStream::connect(socket).expect("connect daemon socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    let mut writer = stream.try_clone().expect("clone socket");
    let mut reader = BufReader::new(stream);

    let hello = Request::hello(
        "hello-1",
        HelloParams {
            client: "hive-cli-test".to_owned(),
            version: "0.1.0".to_owned(),
            protocol: PROTOCOL_VERSION,
        },
    );
    let line = encode_line(&hello).expect("encode hello");
    writer.write_all(line.as_bytes()).expect("write hello");
    writer.flush().expect("flush hello");
    let mut response_line = String::new();
    reader
        .read_line(&mut response_line)
        .expect("read hello response");
    let response: Response = decode_line(&response_line).expect("decode hello response");
    assert!(response.is_ok(), "hello failed: {:?}", response.error);

    let request = Request::new("admin-1", method, params);
    let line = encode_line(&request).expect("encode request");
    writer.write_all(line.as_bytes()).expect("write request");
    writer.flush().expect("flush request");
    response_line.clear();
    reader.read_line(&mut response_line).expect("read response");
    let response: Response = decode_line(&response_line).expect("decode response");
    assert!(response.is_ok(), "`{method}` failed: {:?}", response.error);
    response.result.unwrap_or(Value::Null)
}

#[test]
fn focus_rejects_missing_session_and_missing_daemon() {
    let sandbox = Sandbox::new();

    let missing = sandbox.cli(&["focus"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("usage: hive-cli focus"));

    let offline = sandbox.cli(&["focus", "session-1"]);
    assert_eq!(offline.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&offline.stderr).contains("not running"));
}

#[test]
fn focus_writes_focus_file_for_known_session() {
    let sandbox = Sandbox::new();
    if start_fake_pi_daemon(&sandbox).is_none() {
        eprintln!("skipping: helper binaries are not built next to hive-cli");
        return;
    }
    let project = tempfile::tempdir().expect("project tempdir");
    let created = admin_request(
        &sandbox.socket(),
        "sessions.create",
        serde_json::json!({
            "project": project.path().to_string_lossy(),
            "model": "fake/model",
            "thinking": "high",
            "name": "focus target",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let focus = sandbox.cli(&["focus", &session_id]);
    assert!(
        focus.status.success(),
        "focus failed: {}",
        String::from_utf8_lossy(&focus.stderr)
    );
    assert!(String::from_utf8_lossy(&focus.stdout).contains(&format!("focused {session_id}")));
    let focus_file = sandbox.state.join("focus");
    assert!(focus_file.is_file(), "focus file was not written");
    assert_eq!(
        std::fs::read_to_string(&focus_file).expect("read focus file"),
        format!("{session_id}\n")
    );

    let unknown = sandbox.cli(&["focus", "missing-session"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("not found"));

    let down = sandbox.cli(&["down"]);
    assert!(
        down.status.success(),
        "down failed: {}",
        String::from_utf8_lossy(&down.stderr)
    );
}

#[test]
fn sessions_and_projects_json_reflect_daemon_data() {
    let sandbox = Sandbox::new();
    if start_fake_pi_daemon(&sandbox).is_none() {
        eprintln!("skipping: helper binaries are not built next to hive-cli");
        return;
    }
    let project = tempfile::tempdir().expect("project tempdir");
    let project_path = project.path().to_string_lossy().into_owned();
    let added = admin_request(
        &sandbox.socket(),
        "projects.add",
        serde_json::json!({"path": project_path}),
    );
    assert_eq!(added["path"], project_path);

    let created = admin_request(
        &sandbox.socket(),
        "sessions.create",
        serde_json::json!({
            "project": project_path,
            "model": "fake/model",
            "thinking": "high",
            "name": "CLI session",
        }),
    );
    let session_id = created["id"]
        .as_str()
        .expect("session id in create response")
        .to_owned();

    let projects = sandbox.cli(&["projects", "--json"]);
    assert!(
        projects.status.success(),
        "projects --json failed: {}",
        String::from_utf8_lossy(&projects.stderr)
    );
    let list: Value = serde_json::from_slice(&projects.stdout).expect("projects JSON");
    let list = list.as_array().expect("projects JSON array");
    let entry = list
        .iter()
        .find(|item| item["path"] == project_path)
        .expect("added project is listed");
    assert!(entry.get("name").is_some());
    assert!(entry.get("last_used").is_some());
    assert_eq!(entry["valid"], true);

    let sessions = sandbox.cli(&["sessions", "--json"]);
    assert!(
        sessions.status.success(),
        "sessions --json failed: {}",
        String::from_utf8_lossy(&sessions.stderr)
    );
    let list: Value = serde_json::from_slice(&sessions.stdout).expect("sessions JSON");
    let list = list.as_array().expect("sessions JSON array");
    let entry = list
        .iter()
        .find(|item| item["id"] == session_id)
        .expect("created session is listed");
    assert_eq!(entry["state"], "idle");
    assert_eq!(entry["project_path"], project_path);
    assert_eq!(entry["model"], "fake/model");
    assert_eq!(entry["thinking"], "high");
    assert_eq!(entry["title"], "CLI session");

    let down = sandbox.cli(&["down"]);
    assert!(
        down.status.success(),
        "down failed: {}",
        String::from_utf8_lossy(&down.stderr)
    );
}

#[test]
fn events_without_daemon_fails_with_not_running() {
    let sandbox = Sandbox::new();

    let plain = sandbox.cli(&["events"]);
    assert_eq!(plain.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&plain.stderr).contains("not running"));

    let since = sandbox.cli(&["events", "--since", "5"]);
    assert_eq!(since.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&since.stderr).contains("not running"));
}

#[test]
fn doctor_reports_not_implemented_with_code_two() {
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&["doctor"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not implemented"), "stderr = {stderr}");
    assert!(stderr.contains("doctor"), "stderr = {stderr}");
}
