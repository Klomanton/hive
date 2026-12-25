//! Diagnostics tests for `hive-cli doctor` (plan-v1.1 T25, spec §17.4).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::TempDir;

struct Sandbox {
    _dir: TempDir,
    root: PathBuf,
    runtime: PathBuf,
    data: PathBuf,
    state: PathBuf,
    config: PathBuf,
    bin: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).expect("create bin dir");
        let sandbox = Self {
            runtime: root.join("run"),
            data: root.join("data"),
            state: root.join("state"),
            config: root.join("config"),
            bin,
            root,
            _dir: dir,
        };
        sandbox.install_fake_pi();
        sandbox
    }

    fn install_fake_pi(&self) {
        self.install_pi_script(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo \"pi 0.42.0\"\n  exit 0\nfi\nexit 0\n",
        );
    }

    fn install_pi_script(&self, script: &str) {
        let pi = self.bin.join("pi");
        fs::write(&pi, script).expect("write fake pi");
        let mut perms = fs::metadata(&pi).expect("fake pi metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&pi, perms).expect("chmod fake pi");
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hive-cli"));
        command
            .args(args)
            .env("HIVE_RUNTIME_DIR", &self.runtime)
            .env("HIVE_DATA_DIR", &self.data)
            .env("HIVE_STATE_DIR", &self.state)
            .env("HIVE_CONFIG_DIR", &self.config)
            .env("HOME", &self.root)
            .env("PATH", &self.bin);
        command
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run hive-cli")
    }

    fn socket(&self) -> PathBuf {
        self.runtime.join("hived.sock")
    }

    fn db(&self) -> PathBuf {
        self.data.join("hive.db")
    }
}

fn parse_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "invalid JSON: {err}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn check<'a>(json: &'a Value, name: &str) -> &'a Value {
    json["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .find(|check| check["name"] == name)
        .unwrap_or_else(|| panic!("check `{name}` missing: {json}"))
}

fn hived_binary() -> Option<PathBuf> {
    let cli = Path::new(env!("CARGO_BIN_EXE_hive-cli"));
    let sibling = cli.parent()?.join("hived");
    sibling.is_file().then_some(sibling)
}

#[test]
fn fresh_sandbox_json_reports_no_failures() {
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parse_json(&output);
    assert_eq!(json["ok"], true);
    assert_eq!(json["summary"]["fail"], 0);

    for name in [
        "version", "paths", "config", "socket", "database", "pi", "subs", "modules", "trackers",
    ] {
        let entry = check(&json, name);
        let status = entry["status"].as_str().expect("status string");
        assert!(
            status == "ok" || status == "warn",
            "unexpected status for `{name}`: {entry}"
        );
        assert!(
            entry["detail"]
                .as_str()
                .is_some_and(|detail| !detail.is_empty()),
            "empty detail for `{name}`"
        );
    }
    assert!(json["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .all(|entry| entry["status"] != "fail"));

    // Doctor must not create the XDG directories or files it inspects.
    assert!(!sandbox.config.exists());
    assert!(!sandbox.data.exists());
    assert!(!sandbox.state.exists());
    assert!(!sandbox.runtime.exists());
}

#[test]
fn text_mode_prints_check_lines_and_summary() {
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&["doctor"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for prefix in [
        "[ok] version:",
        "[ok] paths:",
        "[ok] config:",
        "[ok] socket:",
        "[ok] database:",
    ] {
        assert!(
            stdout.lines().any(|line| line.starts_with(prefix)),
            "missing `{prefix}` in:\n{stdout}"
        );
    }
    assert!(stdout.contains("summary:"), "missing summary in:\n{stdout}");
    assert!(stdout.lines().filter(|line| line.starts_with('[')).count() >= 9);
}

#[test]
fn invalid_config_toml_fails_config_check() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.config).expect("create config dir");
    fs::write(
        sandbox.config.join("config.toml"),
        "this is = [not valid toml",
    )
    .expect("write invalid config");

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json = parse_json(&output);
    assert_eq!(json["ok"], false);
    let config = check(&json, "config");
    assert_eq!(config["status"], "fail");
    assert!(config["detail"]
        .as_str()
        .is_some_and(|detail| !detail.is_empty()));
}

fn combined_output(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn broken_config_toml_with_secret_does_not_leak_value() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.config).expect("create config dir");
    let secret = "super-secret-value";
    fs::write(
        sandbox.config.join("config.toml"),
        format!("[pi]\ntoken = \"{secret}\n"),
    )
    .expect("write broken config with secret");

    let text_output = sandbox.cli(&["doctor"]);
    assert_eq!(text_output.status.code(), Some(1));
    let text = combined_output(&text_output);
    assert!(text.contains("[fail] config:"), "text:\n{text}");
    assert!(
        !text.contains(secret),
        "secret leaked into text output:\n{text}"
    );

    let json_output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(json_output.status.code(), Some(1));
    let json_text = combined_output(&json_output);
    assert!(
        !json_text.contains(secret),
        "secret leaked into JSON output:\n{json_text}"
    );
    let json = parse_json(&json_output);
    assert_eq!(json["ok"], false);
    let config = check(&json, "config");
    assert_eq!(config["status"], "fail");
    let detail = config["detail"].as_str().expect("config detail");
    assert!(!detail.contains(secret), "detail = {detail}");
}

#[test]
fn wrong_type_config_value_does_not_leak_value() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.config).expect("create config dir");
    let secret = "secret-value-123";
    fs::write(
        sandbox.config.join("config.toml"),
        format!("[general]\nmax_concurrent_sessions = \"{secret}\"\n"),
    )
    .expect("write wrong-type config value");

    let text_output = sandbox.cli(&["doctor"]);
    assert_eq!(text_output.status.code(), Some(1));
    let text = combined_output(&text_output);
    assert!(text.contains("[fail] config:"), "text:\n{text}");
    assert!(
        !text.contains(secret),
        "secret leaked into text output:\n{text}"
    );

    let json_output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(json_output.status.code(), Some(1));
    let json_text = combined_output(&json_output);
    assert!(
        !json_text.contains(secret),
        "secret leaked into JSON output:\n{json_text}"
    );
    let json = parse_json(&json_output);
    assert_eq!(json["ok"], false);
    let config = check(&json, "config");
    assert_eq!(config["status"], "fail");
    let detail = config["detail"].as_str().expect("config detail");
    assert!(!detail.contains(secret), "detail = {detail}");
}

#[test]
fn secret_key_in_config_fails_without_leaking_value() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.config).expect("create config dir");
    fs::write(
        sandbox.config.join("config.toml"),
        "[pi]\ntoken = \"super-secret-value\"\n",
    )
    .expect("write config with secret");

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json = parse_json(&output);
    let config = check(&json, "config");
    assert_eq!(config["status"], "fail");
    let detail = config["detail"].as_str().expect("config detail");
    assert!(detail.contains("secret key"), "detail = {detail}");
    assert!(!detail.contains("super-secret-value"));
}

#[test]
fn corrupted_database_file_fails_database_check() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.data).expect("create data dir");
    fs::write(sandbox.db(), b"not a sqlite database at all").expect("write garbage db");

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json = parse_json(&output);
    assert_eq!(json["ok"], false);
    let database = check(&json, "database");
    assert_eq!(database["status"], "fail");
    assert!(database["detail"]
        .as_str()
        .is_some_and(|detail| !detail.is_empty()));
}

#[test]
fn socket_with_wrong_permissions_fails_socket_check() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.runtime).expect("create runtime dir");
    let socket = sandbox.socket();
    fs::write(&socket, b"").expect("write fake socket file");
    let mut perms = fs::metadata(&socket)
        .expect("socket metadata")
        .permissions();
    perms.set_mode(0o644);
    fs::set_permissions(&socket, perms).expect("chmod socket");

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let json = parse_json(&output);
    assert_eq!(json["ok"], false);
    let socket_check = check(&json, "socket");
    assert_eq!(socket_check["status"], "fail");
    let detail = socket_check["detail"].as_str().expect("socket detail");
    assert!(detail.contains("0644"), "detail = {detail}");
    assert!(detail.contains("0600"), "detail = {detail}");
}

#[test]
fn daemon_running_reports_socket_and_version_ok() {
    let Some(hived) = hived_binary() else {
        eprintln!("skipping: hived binary is not built next to hive-cli");
        return;
    };
    let Ok(fake_pi) = hive_testkit::binary_path() else {
        eprintln!("skipping: fake-pi binary is not built");
        return;
    };
    let scenario = hive_testkit::scenario_path("basic_run");
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.config).expect("create config dir");
    fs::write(
        sandbox.config.join("config.toml"),
        format!(
            "[pi]\nbinary = \"{}\"\nextra_args = [\"--scenario\", \"{}\"]\n",
            fake_pi.display(),
            scenario.display()
        ),
    )
    .expect("write config");

    let up = sandbox
        .command(&["up"])
        .env("HIVE_HIVED_BIN", &hived)
        .output()
        .expect("run hive-cli up");
    assert!(
        up.status.success(),
        "up failed: {}",
        String::from_utf8_lossy(&up.stderr)
    );
    let socket = sandbox.socket();
    assert!(socket.exists(), "socket was not created");
    let mode = fs::metadata(&socket)
        .expect("socket metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    let output = sandbox.cli(&["doctor", "--json"]);
    let down = sandbox.cli(&["down"]);
    assert!(
        down.status.success(),
        "down failed: {}",
        String::from_utf8_lossy(&down.stderr)
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parse_json(&output);
    assert_eq!(json["ok"], true);
    assert_eq!(json["summary"]["fail"], 0);

    let version = check(&json, "version");
    assert_eq!(version["status"], "ok");
    let detail = version["detail"].as_str().expect("version detail");
    assert!(detail.contains("daemon"), "detail = {detail}");
    assert!(
        detail.contains(env!("CARGO_PKG_VERSION")),
        "detail = {detail}"
    );

    let socket_check = check(&json, "socket");
    assert_eq!(socket_check["status"], "ok");
    let detail = socket_check["detail"].as_str().expect("socket detail");
    assert!(detail.contains("listening"), "detail = {detail}");

    let database = check(&json, "database");
    assert_eq!(database["status"], "ok");
}

#[test]
fn existing_database_is_inspected_read_only() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.data).expect("create data dir");
    let db = sandbox.db();
    {
        let store = hive_store::Store::open(&db).expect("create database");
        assert_eq!(
            store.user_version().expect("schema version"),
            hive_store::SCHEMA_VERSION
        );
    }
    let before = fs::read(&db).expect("read database before doctor");
    assert!(
        before.starts_with(b"SQLite format 3\0"),
        "fixture is not an SQLite database"
    );

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parse_json(&output);
    assert_eq!(json["ok"], true);
    let database = check(&json, "database");
    assert_eq!(database["status"], "ok");
    let detail = database["detail"].as_str().expect("database detail");
    assert!(detail.contains("integrity=ok"), "detail = {detail}");

    let after = fs::read(&db).expect("read database after doctor");
    assert_eq!(
        before,
        after,
        "doctor modified the database file ({} bytes before, {} bytes after)",
        before.len(),
        after.len()
    );
}

#[test]
fn older_schema_version_is_reported_ok() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.data).expect("create data dir");
    let db = sandbox.db();
    {
        let store = hive_store::Store::open(&db).expect("create database");
        assert_eq!(
            store.user_version().expect("schema version"),
            hive_store::SCHEMA_VERSION
        );
    }
    {
        let conn = rusqlite::Connection::open(&db).expect("open fixture database");
        conn.pragma_update(None, "user_version", 1i64)
            .expect("set older user_version");
    }

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parse_json(&output);
    assert_eq!(json["ok"], true);
    let database = check(&json, "database");
    assert_eq!(database["status"], "ok");
    let detail = database["detail"].as_str().expect("database detail");
    assert!(detail.contains("v1"), "detail = {detail}");
    assert!(detail.contains("migrated"), "detail = {detail}");
}

#[test]
fn future_schema_version_fails_database_check() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(&sandbox.data).expect("create data dir");
    let db = sandbox.db();
    {
        let store = hive_store::Store::open(&db).expect("create database");
        assert_eq!(
            store.user_version().expect("schema version"),
            hive_store::SCHEMA_VERSION
        );
    }
    {
        let conn = rusqlite::Connection::open(&db).expect("open fixture database");
        conn.pragma_update(None, "user_version", 99i64)
            .expect("set future user_version");
    }

    let output = sandbox.cli(&["doctor", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json = parse_json(&output);
    assert_eq!(json["ok"], false);
    let database = check(&json, "database");
    assert_eq!(database["status"], "fail");
    let detail = database["detail"].as_str().expect("database detail");
    assert!(detail.contains("99"), "detail = {detail}");
    assert!(detail.contains("newer"), "detail = {detail}");
}

#[test]
fn hanging_pi_version_probe_is_bounded() {
    let sandbox = Sandbox::new();
    // The background sleep inherits the stdout/stderr pipes; killing only the shell would leave
    // the reader threads blocked until it exits.
    sandbox.install_pi_script(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  PATH=/usr/bin:/bin\n  sleep 10 &\n  wait\nfi\nexit 0\n",
    );

    let started = Instant::now();
    let output = sandbox.cli(&["doctor", "--json"]);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(6),
        "doctor took {elapsed:?} with a hanging pi --version probe"
    );
    let json = parse_json(&output);
    let pi = check(&json, "pi");
    let status = pi["status"].as_str().expect("pi status");
    assert!(
        status == "warn" || status == "fail",
        "pi check should warn/fail on timeout: {pi}"
    );
    let detail = pi["detail"].as_str().expect("pi detail");
    assert!(detail.contains("timed out"), "detail = {detail}");
    assert!(matches!(output.status.code(), Some(0) | Some(1)));
}
