//! Tests for `hive-cli update` against a local 127.0.0.1 mock release server.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};
use tempfile::TempDir;

const CURRENT: &str = env!("CARGO_PKG_VERSION");

struct Sandbox {
    _dir: TempDir,
    root: PathBuf,
    runtime: PathBuf,
    config: PathBuf,
    data: PathBuf,
    state: PathBuf,
    shim: PathBuf,
    systemctl_log: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let shim = root.join("shim");
        fs::create_dir_all(&shim).expect("create shim dir");
        let systemctl_log = shim.join("systemctl.log");
        write_systemctl_shim(&shim, &systemctl_log);
        Self {
            runtime: root.join("run"),
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            shim,
            systemctl_log,
            _dir: dir,
            root,
        }
    }

    fn path_with(&self, extra: &[&Path]) -> String {
        let inherited =
            std::env::var_os("PATH").unwrap_or_else(|| std::ffi::OsString::from("/usr/bin:/bin"));
        let mut entries = vec![self.shim.clone()];
        entries.extend(extra.iter().map(|dir| dir.to_path_buf()));
        entries.extend(std::env::split_paths(&inherited));
        std::env::join_paths(entries)
            .expect("join PATH")
            .to_string_lossy()
            .into_owned()
    }

    fn shim_dir(&self) -> &Path {
        &self.shim
    }

    fn systemctl_log(&self) -> &Path {
        &self.systemctl_log
    }

    fn command(&self, api_base: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hive-cli"));
        command
            .args(args)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("XDG_DATA_HOME", &self.data)
            .env("XDG_STATE_HOME", &self.state)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("HIVE_UPDATE_API_BASE", api_base)
            .env("PATH", self.path_with(&[]))
            .env_remove("HIVE_CONFIG_DIR")
            .env_remove("HIVE_DATA_DIR")
            .env_remove("HIVE_STATE_DIR")
            .env_remove("HIVE_RUNTIME_DIR");
        command
    }

    fn cli(&self, api_base: &str, args: &[&str]) -> Output {
        self.command(api_base, args).output().expect("run hive-cli")
    }
}

struct MockServer {
    addr: SocketAddr,
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

type Routes = HashMap<String, (u16, Vec<u8>)>;

impl MockServer {
    fn start(build: impl FnOnce(&str) -> Routes) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        let routes = Arc::new(Mutex::new(build(&base)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_routes = Arc::clone(&routes);
        let thread_requests = Arc::clone(&requests);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut data = Vec::new();
                        let mut buf = [0u8; 4096];
                        loop {
                            match stream.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    data.extend_from_slice(&buf[..n]);
                                    if data.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let text = String::from_utf8_lossy(&data);
                        let mut lines = text.lines();
                        let first = lines.next().unwrap_or("");
                        let path = first
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/")
                            .split('?')
                            .next()
                            .unwrap_or("/")
                            .to_owned();
                        let ua = lines
                            .find_map(|line| {
                                line.split_once(':').and_then(|(key, value)| {
                                    (key.trim().eq_ignore_ascii_case("user-agent"))
                                        .then(|| value.trim().to_owned())
                                })
                            })
                            .unwrap_or_default();
                        if let Ok(mut records) = thread_requests.lock() {
                            records.push(ua);
                        }
                        let (status, body) = thread_routes
                            .lock()
                            .ok()
                            .and_then(|routes| routes.get(&path).cloned())
                            .unwrap_or((404, b"not found".to_vec()));
                        let reason = if status == 200 { "OK" } else { "Status" };
                        let header = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            base,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn base(&self) -> &str {
        &self.base
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = self.addr;
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn tarball_from_entries(version: &str, entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let top = format!("hive-{version}");
    let encoder = GzEncoder::new(Vec::new(), Compression::fast());
    let mut builder = Builder::new(encoder);
    for (relative, data, mode) in entries {
        let mut header = Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(*mode);
        header.set_entry_type(EntryType::Regular);
        header.set_cksum();
        let path = format!("{top}/{relative}");
        builder
            .append_data(&mut header, path, *data)
            .expect("append tar entry");
    }
    let encoder = builder.into_inner().expect("finish tar");
    encoder.finish().expect("finish gzip")
}

fn fake_tarball(version: &str) -> Vec<u8> {
    tarball_from_entries(
        version,
        &[
            ("bin/hive", b"new-hive", 0o755),
            ("bin/hived", b"new-hived", 0o755),
            ("bin/hive-cli", b"new-hive-cli", 0o755),
            (
                "lib/systemd/user/hived.service",
                b"[Unit]\nDescription=hive\nExecStart=/usr/bin/hived\n",
                0o644,
            ),
            (
                "share/applications/hive.desktop",
                b"[Desktop Entry]\nName=Hive\nExec=hive\n",
                0o644,
            ),
            (
                "share/icons/hicolor/scalable/apps/hive.svg",
                b"<svg/>",
                0o644,
            ),
            ("LICENSE", b"MIT", 0o644),
        ],
    )
}

fn release_assets(version: &str, base: &str) -> Vec<Value> {
    let tarball = format!("hive-{version}-linux-x86_64.tar.gz");
    vec![
        json!({
            "name": tarball,
            "browser_download_url": format!("{base}/download/{tarball}"),
        }),
        json!({
            "name": "SHA256SUMS",
            "browser_download_url": format!("{base}/download/SHA256SUMS"),
        }),
    ]
}

fn release_server(tag: &str, version: &str, with_tarball: bool) -> MockServer {
    let tarball = fake_tarball(version);
    let sums = format!(
        "{}  hive-{version}-linux-x86_64.tar.gz\n",
        sha256_hex(&tarball)
    );
    MockServer::start(move |base| {
        let mut routes = Routes::new();
        let body = serde_json::to_vec(&json!({
            "tag_name": tag,
            "assets": release_assets(version, base),
        }))
        .expect("release json");
        routes.insert(
            "/repos/Klomanton/hive/releases/latest".to_owned(),
            (200, body),
        );
        if with_tarball {
            routes.insert(
                format!("/download/hive-{version}-linux-x86_64.tar.gz"),
                (200, tarball.clone()),
            );
            routes.insert(
                "/download/SHA256SUMS".to_owned(),
                (200, sums.clone().into_bytes()),
            );
        }
        routes
    })
}

fn release_server_for_tarball(tag: &str, version: &str, tarball: Vec<u8>) -> MockServer {
    let sums = format!(
        "{}  hive-{version}-linux-x86_64.tar.gz\n",
        sha256_hex(&tarball)
    );
    MockServer::start(move |base| {
        let mut routes = Routes::new();
        let body = serde_json::to_vec(&json!({
            "tag_name": tag,
            "assets": release_assets(version, base),
        }))
        .expect("release json");
        routes.insert(
            "/repos/Klomanton/hive/releases/latest".to_owned(),
            (200, body),
        );
        routes.insert(
            format!("/download/hive-{version}-linux-x86_64.tar.gz"),
            (200, tarball.clone()),
        );
        routes.insert(
            "/download/SHA256SUMS".to_owned(),
            (200, sums.clone().into_bytes()),
        );
        routes
    })
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn check_json_reports_available_update() {
    let server = release_server("v0.4.0", "0.4.0", false);
    let sandbox = Sandbox::new();
    let output = sandbox.cli(server.base(), &["update", "--check", "--json"]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert_eq!(
        text.lines().count(),
        1,
        "expected one JSON document: {text}"
    );
    let json: Value = serde_json::from_str(text.trim()).expect("valid JSON");
    assert_eq!(json["current"], CURRENT);
    assert_eq!(json["latest"], "0.4.0");
    assert_eq!(json["update_available"], true);
    assert_eq!(json["asset"], "hive-0.4.0-linux-x86_64.tar.gz");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].starts_with("hive-updater/"),
        "UA: {}",
        requests[0]
    );
}

#[test]
fn check_text_reports_available_and_up_to_date() {
    let server = release_server("v0.4.0", "0.4.0", false);
    let sandbox = Sandbox::new();
    let output = sandbox.cli(server.base(), &["update", "--check"]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(&format!(
            "current {CURRENT}, latest 0.4.0: update available"
        )),
        "stdout: {}",
        stdout(&output)
    );

    let current_server = release_server(&format!("v{CURRENT}"), CURRENT, false);
    let output = sandbox.cli(current_server.base(), &["update", "--check"]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(&format!(
            "current {CURRENT} is up to date (latest {CURRENT})"
        )),
        "stdout: {}",
        stdout(&output)
    );
}

#[test]
fn update_installs_into_prefix_and_does_not_start_missing_daemon() {
    let server = release_server("v0.4.0", "0.4.0", true);
    let sandbox = Sandbox::new();
    let prefix = TempDir::new().expect("prefix");
    let bin = prefix.path().join("bin");
    fs::create_dir_all(&bin).expect("create old bin");
    for name in ["hive", "hived", "hive-cli"] {
        let path = bin.join(name);
        fs::write(&path, format!("old-{name}")).expect("write old binary");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod old binary");
    }
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(server.base(), &["update", "--prefix", &prefix_arg]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        fs::read_to_string(bin.join("hive")).expect("read hive"),
        "new-hive"
    );
    assert_eq!(
        fs::read_to_string(bin.join("hived")).expect("read hived"),
        "new-hived"
    );
    assert_eq!(
        fs::read_to_string(bin.join("hive-cli")).expect("read hive-cli"),
        "new-hive-cli"
    );
    assert_eq!(
        fs::metadata(bin.join("hive"))
            .expect("meta")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    let unit = fs::read_to_string(prefix.path().join("lib/systemd/user/hived.service"))
        .expect("read installed unit");
    assert!(
        unit.contains(&format!("ExecStart={prefix_arg}/bin/hived")),
        "unit: {unit}"
    );
    let desktop = fs::read_to_string(prefix.path().join("share/applications/hive.desktop"))
        .expect("read installed desktop");
    assert!(
        desktop.contains(&format!("Exec={prefix_arg}/bin/hive")),
        "desktop: {desktop}"
    );
    assert!(prefix
        .path()
        .join("share/icons/hicolor/scalable/apps/hive.svg")
        .is_file());
    assert!(!prefix.path().join("LICENSE").exists());
    let text = stdout(&output);
    assert!(
        text.contains(&format!("updated hive {CURRENT} -> 0.4.0 in {prefix_arg}")),
        "stdout: {text}"
    );
    assert!(
        text.contains("hive daemon is not running"),
        "stdout: {text}"
    );
    assert!(!sandbox.runtime.join("hive/hived.sock").exists());
    assert!(!prefix.path().join("bin/hive.tmp.1").exists());
}

#[test]
fn update_reports_already_up_to_date() {
    let server = release_server(&format!("v{CURRENT}"), CURRENT, true);
    let sandbox = Sandbox::new();
    let prefix = TempDir::new().expect("prefix");
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(server.base(), &["update", "--prefix", &prefix_arg]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains(&format!("hive {CURRENT} is up to date")),
        "stdout: {}",
        stdout(&output)
    );
    assert!(!prefix.path().join("bin").exists());
}

#[test]
fn unknown_flag_and_argument_exit_with_code_two() {
    let sandbox = Sandbox::new();
    for args in [
        vec!["update", "--wat"],
        vec!["update", "unexpected"],
        vec!["update", "--prefix"],
    ] {
        let output = sandbox.cli("http://127.0.0.1:1", &args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "args {args:?}, stderr: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).contains("hive-cli:"),
            "stderr: {}",
            stderr(&output)
        );
    }
}

#[test]
fn unreachable_api_exits_with_code_one() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind closed port");
    let addr = listener.local_addr().expect("addr");
    drop(listener);
    let base = format!("http://{addr}");
    let sandbox = Sandbox::new();
    let output = sandbox.cli(&base, &["update", "--check"]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("update check failed"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn check_json_up_to_date_has_null_asset() {
    let server = release_server(&format!("v{CURRENT}"), CURRENT, false);
    let sandbox = Sandbox::new();
    let output = sandbox.cli(server.base(), &["update", "--check", "--json"]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let json: Value = serde_json::from_str(stdout(&output).trim()).expect("valid JSON");
    assert_eq!(json["current"], CURRENT);
    assert_eq!(json["latest"], CURRENT);
    assert_eq!(json["update_available"], false);
    assert!(json["asset"].is_null(), "asset must be null: {json}");
}

#[test]
fn update_json_without_check_is_a_usage_error() {
    let sandbox = Sandbox::new();
    let prefix = TempDir::new().expect("prefix");
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(
        "http://127.0.0.1:1",
        &["update", "--json", "--prefix", &prefix_arg],
    );
    assert_eq!(output.status.code(), Some(2), "stderr: {}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("--json"), "stderr: {err}");
    assert!(!prefix.path().join("bin").exists());
}

#[test]
fn update_accepts_prefix_equals_form() {
    let server = release_server("v0.4.0", "0.4.0", true);
    let sandbox = Sandbox::new();
    let prefix = TempDir::new().expect("prefix");
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let option = format!("--prefix={prefix_arg}");
    let output = sandbox.cli(server.base(), &["update", &option]);
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert_eq!(
        fs::read_to_string(prefix.path().join("bin/hive")).expect("read hive"),
        "new-hive"
    );
    assert_eq!(
        fs::read_to_string(prefix.path().join("bin/hived")).expect("read hived"),
        "new-hived"
    );
    assert!(stdout(&output).contains(&format!("in {prefix_arg}")));
}

#[test]
fn apply_staged_option_is_rejected_as_unknown() {
    let sandbox = Sandbox::new();
    let staged = TempDir::new().expect("staged");
    let prefix = TempDir::new().expect("prefix");
    let staged_arg = staged.path().to_string_lossy().into_owned();
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(
        "http://127.0.0.1:1",
        &[
            "update",
            "--apply-staged",
            &staged_arg,
            "--prefix",
            &prefix_arg,
        ],
    );
    assert_eq!(output.status.code(), Some(2), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("unknown option"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!prefix.path().join("bin").exists());
}

#[test]
fn update_download_failure_exits_one_and_leaves_prefix_untouched() {
    let server = release_server("v0.4.0", "0.4.0", false);
    let sandbox = Sandbox::new();
    let prefix = TempDir::new().expect("prefix");
    let bin = prefix.path().join("bin");
    fs::create_dir_all(&bin).expect("create old bin");
    for name in ["hive", "hived", "hive-cli"] {
        let path = bin.join(name);
        fs::write(&path, format!("old-{name}")).expect("write old");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod old");
    }
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(server.base(), &["update", "--prefix", &prefix_arg]);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("update failed"),
        "stderr: {}",
        stderr(&output)
    );
    for name in ["hive", "hived", "hive-cli"] {
        assert_eq!(
            fs::read_to_string(bin.join(name)).expect("read old"),
            format!("old-{name}")
        );
    }
}

fn write_systemctl_shim(dir: &Path, log: &Path) {
    let systemctl = dir.join("systemctl");
    fs::write(
        &systemctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\nexit 0\n",
            log.display()
        ),
    )
    .expect("write fake systemctl");
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755))
        .expect("chmod fake systemctl");
}

fn write_sudo_shim(dir: &std::path::Path, marker: &std::path::Path) {
    let sudo = dir.join("sudo");
    fs::write(
        &sudo,
        format!(
            "#!/bin/sh\nprintf ran > \"{}\"\nexit 99\n",
            marker.display()
        ),
    )
    .expect("write fake sudo");
    fs::set_permissions(&sudo, fs::Permissions::from_mode(0o755)).expect("chmod fake sudo");
}

#[test]
fn update_default_install_is_user_local_and_never_runs_sudo() {
    let server = release_server("v0.4.0", "0.4.0", true);
    let sandbox = Sandbox::new();
    let shim = TempDir::new().expect("shim");
    let marker = shim.path().join("sudo.marker");
    write_sudo_shim(shim.path(), &marker);
    let path = sandbox.path_with(&[shim.path()]);
    let shim_dir = sandbox.shim_dir().to_string_lossy().into_owned();
    assert_eq!(
        path.split(':').next(),
        Some(shim_dir.as_str()),
        "systemctl shim dir must be first in PATH: {path}"
    );
    let output = sandbox
        .command(server.base(), &["update"])
        .env("PATH", path)
        .output()
        .expect("run hive-cli update");
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    assert!(!marker.exists(), "sudo must never be invoked");
    let systemctl_log =
        fs::read_to_string(sandbox.systemctl_log()).expect("read systemctl shim log");
    assert_eq!(
        systemctl_log.trim(),
        "--user daemon-reload",
        "systemctl invocations: {systemctl_log:?}"
    );

    let local = sandbox.root.join(".local");
    let local_arg = local.to_string_lossy().into_owned();
    for name in ["hive", "hived", "hive-cli"] {
        let path = local.join("bin").join(name);
        let body = fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {path:?}: {err}"));
        assert!(
            body.starts_with("new-"),
            "unexpected content in {path:?}: {body}"
        );
    }
    let unit_path = local.join("share/systemd/user/hived.service");
    let unit = fs::read_to_string(&unit_path).expect("read user unit");
    assert!(
        unit.contains(&format!("ExecStart={local_arg}/bin/hived")),
        "unit: {unit}"
    );
    let desktop_path = local.join("share/applications/hive.desktop");
    let desktop = fs::read_to_string(&desktop_path).expect("read user desktop");
    assert!(
        desktop.contains(&format!("Exec={local_arg}/bin/hive")),
        "desktop: {desktop}"
    );
    assert!(local
        .join("share/icons/hicolor/scalable/apps/hive.svg")
        .is_file());
    assert!(!local.join("lib/systemd/user").exists());

    let text = stdout(&output);
    assert!(text.contains("updated hive"), "stdout: {text}");
    assert!(text.contains(&local_arg), "stdout: {text}");
}

#[test]
fn update_unwritable_prefix_exits_one_without_sudo() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("running as root; skipping unwritable prefix check");
        return;
    }
    let server = release_server("v0.4.0", "0.4.0", true);
    let sandbox = Sandbox::new();
    let locked = TempDir::new().expect("locked");
    let locked_root = locked.path().to_path_buf();
    let prefix = locked_root.join("usr");
    let bin = prefix.join("bin");
    fs::create_dir_all(&bin).expect("create old bin");
    for name in ["hive", "hived", "hive-cli"] {
        let path = bin.join(name);
        fs::write(&path, format!("old-{name}")).expect("write old binary");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod old");
    }
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).expect("chmod bin");
    let probe = bin.join(".probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        let _ = fs::set_permissions(&bin, fs::Permissions::from_mode(0o755));
        eprintln!("cannot make prefix read-only; skipping unwritable prefix check");
        return;
    }
    let shim = TempDir::new().expect("shim");
    let marker = shim.path().join("sudo.marker");
    write_sudo_shim(shim.path(), &marker);
    let path = sandbox.path_with(&[shim.path()]);
    let prefix_arg = prefix.to_string_lossy().into_owned();
    let output = sandbox
        .command(server.base(), &["update", "--prefix", &prefix_arg])
        .env("PATH", path)
        .output()
        .expect("run hive-cli update");
    let _ = fs::set_permissions(&bin, fs::Permissions::from_mode(0o755));
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("permission denied"), "stderr: {err}");
    assert!(!marker.exists(), "sudo must never be invoked");
    for name in ["hive", "hived", "hive-cli"] {
        assert_eq!(
            fs::read_to_string(bin.join(name)).expect("read old binary"),
            format!("old-{name}")
        );
    }
}

#[test]
fn update_default_install_warns_about_shadowed_programs_in_path() {
    let server = release_server("v0.4.0", "0.4.0", true);
    let sandbox = Sandbox::new();
    let decoy = TempDir::new().expect("decoy");
    let decoy_hive = decoy.path().join("hive");
    fs::write(&decoy_hive, "#!/bin/sh\nexit 0\n").expect("write decoy hive");
    fs::set_permissions(&decoy_hive, fs::Permissions::from_mode(0o755)).expect("chmod decoy");
    let path = sandbox.path_with(&[decoy.path()]);
    let output = sandbox
        .command(server.base(), &["update"])
        .env("PATH", path)
        .output()
        .expect("run hive-cli update");
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("in PATH resolves to"), "stderr: {err}");
    assert!(
        err.contains(&decoy_hive.to_string_lossy().into_owned()),
        "stderr: {err}"
    );

    // A noncanonical PATH entry that points at the install dir must not warn.
    let noncanonical = PathBuf::from(format!("{}/.local/bin/../bin/", sandbox.root.display()));
    let shim_dir = sandbox.shim_dir().to_string_lossy().into_owned();
    let path = format!("{shim_dir}:{}:/usr/bin:/bin", noncanonical.display());
    let output = sandbox
        .command(server.base(), &["update"])
        .env("PATH", path)
        .output()
        .expect("run hive-cli update with noncanonical PATH");
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(&output));
    let err = stderr(&output);
    assert!(!err.contains("in PATH resolves to"), "stderr: {err}");
    let systemctl_log =
        fs::read_to_string(sandbox.systemctl_log()).expect("read systemctl shim log");
    assert_eq!(
        systemctl_log.lines().collect::<Vec<_>>(),
        ["--user daemon-reload", "--user daemon-reload"],
        "systemctl invocations: {systemctl_log:?}"
    );
}

fn hived_binary() -> Option<PathBuf> {
    let cli = std::path::Path::new(env!("CARGO_BIN_EXE_hive-cli"));
    let sibling = cli.parent()?.join("hived");
    sibling.is_file().then_some(sibling)
}

#[test]
fn update_restarts_running_daemon_with_new_binary() {
    let Some(hived_src) = hived_binary() else {
        eprintln!("skipping: hived binary is not built next to hive-cli");
        return;
    };
    let cli_src = PathBuf::from(env!("CARGO_BIN_EXE_hive-cli"));
    let cli_bytes = fs::read(&cli_src).expect("read hive-cli");
    let hived_bytes = fs::read(&hived_src).expect("read hived");
    let tarball = tarball_from_entries(
        "0.4.0",
        &[
            ("bin/hive", b"#!/bin/sh\nexit 0\n", 0o755),
            ("bin/hived", &hived_bytes, 0o755),
            ("bin/hive-cli", &cli_bytes, 0o755),
            (
                "lib/systemd/user/hived.service",
                b"[Unit]\nDescription=hive\nExecStart=/usr/bin/hived\n",
                0o644,
            ),
            (
                "share/applications/hive.desktop",
                b"[Desktop Entry]\nName=Hive\nExec=hive\n",
                0o644,
            ),
            (
                "share/icons/hicolor/scalable/apps/hive.svg",
                b"<svg/>",
                0o644,
            ),
            ("LICENSE", b"MIT", 0o644),
        ],
    );
    let server = release_server_for_tarball("v0.4.0", "0.4.0", tarball);
    let sandbox = Sandbox::new();
    let up = sandbox
        .command(server.base(), &["up"])
        .env("HIVE_HIVED_BIN", &hived_src)
        .output()
        .expect("run hive-cli up");
    assert!(up.status.success(), "up failed: {}", stderr(&up));
    assert!(sandbox.runtime.join("hive/hived.sock").exists());
    let pid_file = sandbox.runtime.join("hive/hived.pid");
    let old_pid = fs::read_to_string(&pid_file)
        .expect("read old pid")
        .trim()
        .to_owned();

    let prefix = TempDir::new().expect("prefix");
    let prefix_arg = prefix.path().to_string_lossy().into_owned();
    let output = sandbox.cli(server.base(), &["update", "--prefix", &prefix_arg]);
    let update_code = output.status.code();
    let update_stdout = stdout(&output);
    let update_stderr = stderr(&output);

    let status_output = sandbox.cli(server.base(), &["status", "--json"]);
    let status_code = status_output.status.code();
    let status_json: Value = serde_json::from_slice(&status_output.stdout).unwrap_or(Value::Null);
    let new_pid = fs::read_to_string(&pid_file)
        .map(|text| text.trim().to_owned())
        .unwrap_or_default();
    let exe_target = fs::read_link(format!("/proc/{new_pid}/exe")).ok();
    let down = sandbox.cli(server.base(), &["down"]);
    assert!(down.status.success(), "down failed: {}", stderr(&down));

    assert_eq!(
        update_code,
        Some(0),
        "stdout: {update_stdout}\nstderr: {update_stderr}"
    );
    assert!(
        update_stdout.contains("hive daemon restarted"),
        "stdout: {update_stdout}"
    );
    assert_ne!(old_pid, new_pid, "daemon pid must change after update");
    assert_eq!(status_code, Some(0), "stderr: {}", stderr(&status_output));
    assert_eq!(status_json["daemon"]["running"], true, "{status_json}");
    assert_eq!(
        fs::read(prefix.path().join("bin/hived")).expect("read installed hived"),
        hived_bytes
    );
    assert_eq!(
        fs::read(prefix.path().join("bin/hive-cli")).expect("read installed hive-cli"),
        cli_bytes
    );
    let expected_exe = prefix
        .path()
        .join("bin/hived")
        .canonicalize()
        .expect("canonical prefix hived");
    if let Some(exe_target) = exe_target {
        let resolved = exe_target.canonicalize().unwrap_or(exe_target);
        assert_eq!(
            resolved, expected_exe,
            "daemon must run the new prefix binary"
        );
    }
}
