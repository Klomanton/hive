//! Offline integration tests for hive-update against a local 127.0.0.1 mock server.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flate2::write::GzEncoder;
use flate2::Compression;
use hive_update::{
    check_latest, download_and_verify, extract_tarball, install, install_release, CheckResult,
    UpdateError, MAX_ARCHIVE_BYTES,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};
use tempfile::TempDir;

#[derive(Debug, Clone)]
struct RequestRecord {
    path: String,
    user_agent: Option<String>,
    accept: Option<String>,
}

struct MockServer {
    addr: SocketAddr,
    base: String,
    requests: Arc<Mutex<Vec<RequestRecord>>>,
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
                        let mut user_agent = None;
                        let mut accept = None;
                        for line in lines {
                            if let Some((key, value)) = line.split_once(':') {
                                match key.trim().to_ascii_lowercase().as_str() {
                                    "user-agent" => user_agent = Some(value.trim().to_owned()),
                                    "accept" => accept = Some(value.trim().to_owned()),
                                    _ => {}
                                }
                            }
                        }
                        if let Ok(mut records) = thread_requests.lock() {
                            records.push(RequestRecord {
                                path: path.clone(),
                                user_agent,
                                accept,
                            });
                        }
                        let (status, body) = thread_routes
                            .lock()
                            .ok()
                            .and_then(|routes| routes.get(&path).cloned())
                            .unwrap_or((404, b"not found".to_vec()));
                        let reason = match status {
                            200 => "OK",
                            404 => "Not Found",
                            500 => "Internal Server Error",
                            _ => "Status",
                        };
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

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn requests(&self) -> Vec<RequestRecord> {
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

struct TarEntry {
    name: String,
    data: Vec<u8>,
    mode: u32,
    kind: EntryKind,
}

enum EntryKind {
    Regular,
    Directory,
    Symlink,
}

fn file_entry(name: impl Into<String>, data: &[u8], mode: u32) -> TarEntry {
    TarEntry {
        name: name.into(),
        data: data.to_vec(),
        mode,
        kind: EntryKind::Regular,
    }
}

fn dir_entry(name: impl Into<String>) -> TarEntry {
    TarEntry {
        name: name.into(),
        data: Vec::new(),
        mode: 0o755,
        kind: EntryKind::Directory,
    }
}

fn symlink_entry(name: impl Into<String>, target: &str) -> TarEntry {
    TarEntry {
        name: name.into(),
        data: target.as_bytes().to_vec(),
        mode: 0o777,
        kind: EntryKind::Symlink,
    }
}

fn build_tar(entries: &[TarEntry]) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = Builder::new(encoder);
    for entry in entries {
        let mut header = Header::new_gnu();
        header.set_size(entry.data.len() as u64);
        header.set_mode(entry.mode);
        header.set_entry_type(match entry.kind {
            EntryKind::Regular => EntryType::Regular,
            EntryKind::Directory => EntryType::Directory,
            EntryKind::Symlink => EntryType::Symlink,
        });
        if matches!(entry.kind, EntryKind::Symlink) {
            let old = header.as_old_mut();
            let bytes = entry.data.as_slice();
            let len = bytes.len().min(old.linkname.len());
            old.linkname[..len].copy_from_slice(&bytes[..len]);
            header.set_size(0);
        }
        let name = entry.name.as_bytes();
        assert!(name.len() < 100, "test entry name must fit in a gnu header");
        {
            let old = header.as_old_mut();
            old.name[..name.len()].copy_from_slice(name);
        }
        header.set_cksum();
        let data: &[u8] = if matches!(entry.kind, EntryKind::Symlink) {
            &[]
        } else {
            &entry.data
        };
        builder.append(&header, data).expect("append tar entry");
    }
    let encoder = builder.into_inner().expect("finish tar builder");
    encoder.finish().expect("finish gzip")
}

fn release_assets(version: &str, base: &str) -> Vec<serde_json::Value> {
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

fn release_body(tag: &str, assets: Vec<serde_json::Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"tag_name": tag, "assets": assets})).expect("release json")
}

const RELEASE_PATH: &str = "/repos/Klomanton/hive/releases/latest";

fn good_release_tarball(version: &str) -> Vec<u8> {
    let top = format!("hive-{version}");
    build_tar(&[
        dir_entry(top.clone()),
        file_entry(format!("{top}/bin/hive"), b"new-hive-binary", 0o755),
        file_entry(format!("{top}/bin/hived"), b"new-hived-binary", 0o755),
        file_entry(format!("{top}/bin/hive-cli"), b"new-hive-cli-binary", 0o755),
        file_entry(
            format!("{top}/lib/systemd/user/hived.service"),
            b"[Unit]\nDescription=hive\n",
            0o644,
        ),
        file_entry(
            format!("{top}/share/applications/hive.desktop"),
            b"[Desktop Entry]\nName=Hive\n",
            0o644,
        ),
        file_entry(
            format!("{top}/share/icons/hicolor/scalable/apps/hive.svg"),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            0o644,
        ),
        file_entry(format!("{top}/LICENSE"), b"MIT", 0o644),
        file_entry(format!("{top}/README.md"), b"# hive", 0o644),
    ])
}

fn server_for_release(
    tag: &str,
    version: &str,
    tarball: Option<Vec<u8>>,
    sums_body: Option<String>,
) -> MockServer {
    MockServer::start(move |base| {
        let mut routes = Routes::new();
        let assets = release_assets(version, base);
        let body = release_body(tag, assets);
        routes.insert(RELEASE_PATH.to_owned(), (200, body));
        if let Some(tarball) = tarball {
            routes.insert(
                format!("/download/hive-{version}-linux-x86_64.tar.gz"),
                (200, tarball),
            );
        }
        if let Some(sums) = sums_body {
            routes.insert("/download/SHA256SUMS".to_owned(), (200, sums.into_bytes()));
        }
        routes
    })
}

fn sums_for(tarball: &[u8], asset: &str) -> String {
    format!("{}  {}\n", sha256_hex(tarball), asset)
}

fn write_old_prefix(prefix: &Path) {
    let bin = prefix.join("bin");
    fs::create_dir_all(&bin).expect("create old bin");
    for name in ["hive", "hived", "hive-cli"] {
        let path = bin.join(name);
        fs::write(&path, format!("old-{name}")).expect("write old binary");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod old binary");
    }
}

fn assert_no_temps(root: &Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if !dir.exists() {
            continue;
        }
        for entry in fs::read_dir(&dir).expect("read dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp."), "temporary file left: {path:?}");
            if entry.file_type().expect("file type").is_dir() {
                stack.push(path);
            }
        }
    }
}

fn assert_old_prefix_intact(prefix: &Path) {
    for name in ["hive", "hived", "hive-cli"] {
        let path = prefix.join("bin").join(name);
        assert_eq!(
            fs::read_to_string(&path).expect("read old binary"),
            format!("old-{name}")
        );
    }
    assert!(!prefix.join("lib").exists());
    assert!(!prefix.join("share").exists());
    assert_no_temps(prefix);
}

#[test]
fn newer_release_is_available_and_request_headers_are_set() {
    let tarball = good_release_tarball("0.3.0");
    let sums = sums_for(&tarball, "hive-0.3.0-linux-x86_64.tar.gz");
    let server = server_for_release("v0.3.0", "0.3.0", Some(tarball), Some(sums));
    let result = check_latest("0.2.0", server.base()).expect("check latest");
    assert_eq!(result.current, "0.2.0");
    assert_eq!(result.latest, "0.3.0");
    assert!(result.update_available);
    assert_eq!(
        result.asset_name.as_deref(),
        Some("hive-0.3.0-linux-x86_64.tar.gz")
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, "/repos/Klomanton/hive/releases/latest");
    assert_eq!(
        requests[0].user_agent.as_deref(),
        Some(format!("hive-updater/{}", env!("CARGO_PKG_VERSION")).as_str())
    );
    assert_eq!(
        requests[0].accept.as_deref(),
        Some("application/vnd.github+json")
    );
}

#[test]
fn equal_and_older_releases_are_not_available() {
    for (tag, version) in [("v0.2.0", "0.2.0"), ("v0.1.9", "0.1.9")] {
        let server = server_for_release(tag, version, None, None);
        let result = check_latest("0.2.0", server.base()).expect("check latest");
        assert!(!result.update_available, "tag {tag}");
        assert_eq!(result.latest, version);
        assert_eq!(result.asset_name, None);
        assert_eq!(result.asset_url, None);
        assert_eq!(result.checksum_url, None);
    }
}

#[test]
fn semver_comparison_handles_multi_digit_minor_versions() {
    let newer = server_for_release("v0.10.0", "0.10.0", None, None);
    let result = check_latest("0.9.0", newer.base()).expect("check latest");
    assert!(result.update_available, "0.10.0 must be newer than 0.9.0");
    assert_eq!(result.latest, "0.10.0");

    let older = server_for_release("v0.9.0", "0.9.0", None, None);
    let result = check_latest("0.10.0", older.base()).expect("check latest");
    assert!(!result.update_available, "0.9.0 must be older than 0.10.0");
    assert_eq!(result.latest, "0.9.0");
}

#[test]
fn invalid_tag_broken_json_and_http_errors_are_reported() {
    let bad_tag = MockServer::start(|base| {
        let mut routes = Routes::new();
        routes.insert(
            RELEASE_PATH.to_owned(),
            (
                200,
                release_body("vnot-a-version", release_assets("0.3.0", base)),
            ),
        );
        routes
    });
    let err = check_latest("0.2.0", bad_tag.base()).expect_err("invalid tag");
    assert!(
        matches!(err, UpdateError::InvalidVersion { .. }),
        "got {err:?}"
    );

    let broken = MockServer::start(|_| {
        let mut routes = Routes::new();
        routes.insert(RELEASE_PATH.to_owned(), (200, b"{not json".to_vec()));
        routes
    });
    let err = check_latest("0.2.0", broken.base()).expect_err("broken json");
    assert!(matches!(err, UpdateError::Response { .. }), "got {err:?}");

    let not_found = MockServer::start(|_| Routes::new());
    let err = check_latest("0.2.0", not_found.base()).expect_err("404");
    assert!(err.to_string().contains("404"), "got {err}");

    let server_error = MockServer::start(|_| {
        let mut routes = Routes::new();
        routes.insert(RELEASE_PATH.to_owned(), (500, b"boom".to_vec()));
        routes
    });
    let err = check_latest("0.2.0", server_error.base()).expect_err("500");
    assert!(err.to_string().contains("500"), "got {err}");
}

#[test]
fn missing_tarball_or_sums_asset_is_an_error() {
    let no_tarball = MockServer::start(|base| {
        let mut routes = Routes::new();
        let assets = vec![json!({
            "name": "SHA256SUMS",
            "browser_download_url": format!("{base}/download/SHA256SUMS"),
        })];
        routes.insert(
            RELEASE_PATH.to_owned(),
            (200, release_body("v0.3.0", assets)),
        );
        routes
    });
    let err = check_latest("0.2.0", no_tarball.base()).expect_err("missing tarball");
    assert!(
        err.to_string().contains("hive-0.3.0-linux-x86_64.tar.gz"),
        "got {err}"
    );

    let no_sums = MockServer::start(|base| {
        let mut routes = Routes::new();
        let assets = vec![json!({
            "name": "hive-0.3.0-linux-x86_64.tar.gz",
            "browser_download_url": format!("{base}/download/hive-0.3.0-linux-x86_64.tar.gz"),
        })];
        routes.insert(
            RELEASE_PATH.to_owned(),
            (200, release_body("v0.3.0", assets)),
        );
        routes
    });
    let err = check_latest("0.2.0", no_sums.base()).expect_err("missing SHA256SUMS");
    assert!(err.to_string().contains("SHA256SUMS"), "got {err}");
}

#[test]
fn successful_install_replaces_files_with_modes_and_skips_license() {
    let version = "0.3.0";
    let tarball = good_release_tarball(version);
    let asset = format!("hive-{version}-linux-x86_64.tar.gz");
    let checksum = sha256_hex(&tarball);
    // Uppercase checksum verifies case-insensitive comparison as well.
    let sums = format!("{}  {}\n\n", checksum.to_uppercase(), asset);
    let server = server_for_release("v0.3.0", version, Some(tarball.clone()), Some(sums));
    let prefix = TempDir::new().expect("prefix");
    write_old_prefix(prefix.path());

    let result = check_latest("0.2.0", server.base()).expect("check");
    let downloaded = download_and_verify(server.base(), &result).expect("download");
    assert_eq!(downloaded.sha256, checksum);
    let files = install_release(server.base(), &result, prefix.path()).expect("install");
    assert_eq!(files.files.len(), 6);

    assert_eq!(
        fs::read_to_string(prefix.path().join("bin/hive")).expect("read hive"),
        "new-hive-binary"
    );
    assert_eq!(
        fs::read_to_string(prefix.path().join("bin/hived")).expect("read hived"),
        "new-hived-binary"
    );
    assert_eq!(
        fs::read_to_string(prefix.path().join("bin/hive-cli")).expect("read hive-cli"),
        "new-hive-cli-binary"
    );
    for bin in ["hive", "hived", "hive-cli"] {
        let mode = fs::metadata(prefix.path().join("bin").join(bin))
            .expect("bin metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755, "mode of bin/{bin}");
    }
    for optional in [
        "lib/systemd/user/hived.service",
        "share/applications/hive.desktop",
        "share/icons/hicolor/scalable/apps/hive.svg",
    ] {
        let path = prefix.path().join(optional);
        assert!(path.is_file(), "missing optional {optional}");
        let mode = fs::metadata(&path)
            .expect("optional metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o644, "mode of {optional}");
    }
    assert!(!prefix.path().join("LICENSE").exists());
    assert!(!prefix.path().join("README.md").exists());
    assert_no_temps(prefix.path());
}

#[test]
fn mismatch_and_missing_checksum_leave_prefix_untouched() {
    let version = "0.3.0";
    let tarball = good_release_tarball(version);
    let asset = format!("hive-{version}-linux-x86_64.tar.gz");
    let wrong = format!("{}  {}\n", "0".repeat(64), asset);
    let server = server_for_release("v0.3.0", version, Some(tarball.clone()), Some(wrong));
    let prefix = TempDir::new().expect("prefix");
    write_old_prefix(prefix.path());
    let result = check_latest("0.2.0", server.base()).expect("check");
    let err = install_release(server.base(), &result, prefix.path()).expect_err("bad checksum");
    assert!(
        matches!(err, UpdateError::ChecksumMismatch { .. }),
        "got {err:?}"
    );
    assert_old_prefix_intact(prefix.path());

    let other_sums = format!("{}  some-other-file.tar.gz\n", sha256_hex(&tarball));
    let server = server_for_release("v0.3.0", version, Some(tarball), Some(other_sums));
    let result = check_latest("0.2.0", server.base()).expect("check");
    let err = install_release(server.base(), &result, prefix.path()).expect_err("missing line");
    assert!(
        matches!(err, UpdateError::MissingChecksum { .. }),
        "got {err:?}"
    );
    assert_old_prefix_intact(prefix.path());
}

#[test]
fn non_https_asset_url_is_rejected() {
    let result = CheckResult {
        current: "0.2.0".to_owned(),
        latest: "0.3.0".to_owned(),
        update_available: true,
        asset_name: Some("hive-0.3.0-linux-x86_64.tar.gz".to_owned()),
        asset_url: Some("http://127.0.0.1:1/hive-0.3.0-linux-x86_64.tar.gz".to_owned()),
        checksum_url: Some(
            "https://api.github.com/repos/Klomanton/hive/releases/assets/1".to_owned(),
        ),
    };
    let err = download_and_verify("https://api.github.com", &result).expect_err("http asset");
    assert!(matches!(err, UpdateError::UnsafeUrl { .. }), "got {err:?}");

    let server = MockServer::start(|_base| Routes::new());
    let result = CheckResult {
        current: "0.2.0".to_owned(),
        latest: "0.3.0".to_owned(),
        update_available: true,
        asset_name: Some("hive-0.3.0-linux-x86_64.tar.gz".to_owned()),
        asset_url: Some("http://127.0.0.1:1/file.tar.gz".to_owned()),
        checksum_url: Some(server.url("/SHA256SUMS")),
    };
    let err = download_and_verify(server.base(), &result).expect_err("other local port");
    assert!(matches!(err, UpdateError::UnsafeUrl { .. }), "got {err:?}");

    for (api_base, url) in [
        (
            "http://127.0.0.1:8080",
            "http://127.0.0.1.evil:8080/file.tar.gz",
        ),
        (
            "http://localhost:8080",
            "http://localhostfoo:8080/file.tar.gz",
        ),
        (
            "http://127.0.0.1.evil:8080",
            "http://127.0.0.1.evil:8080/file.tar.gz",
        ),
    ] {
        let result = CheckResult {
            current: "0.2.0".to_owned(),
            latest: "0.3.0".to_owned(),
            update_available: true,
            asset_name: Some("hive-0.3.0-linux-x86_64.tar.gz".to_owned()),
            asset_url: Some(url.to_owned()),
            checksum_url: Some(
                "https://api.github.com/repos/Klomanton/hive/releases/assets/1".to_owned(),
            ),
        };
        let err = download_and_verify(api_base, &result).expect_err("lookalike local host");
        assert!(
            matches!(err, UpdateError::UnsafeUrl { .. }),
            "{api_base} / {url}: got {err:?}"
        );
    }
}

#[test]
fn traversal_and_absolute_entries_are_rejected_and_nothing_installed() {
    let version = "0.3.0";
    let pid = std::process::id();
    let evil_relative = format!("../hive-update-evil-{pid}.txt");
    let evil_absolute = format!("/tmp/hive-update-abs-{pid}.txt");
    for evil_name in [evil_relative.clone(), evil_absolute.clone()] {
        let top = format!("hive-{version}");
        let tarball = build_tar(&[
            dir_entry(top.clone()),
            file_entry(format!("{top}/bin/hive"), b"hive", 0o755),
            file_entry(format!("{top}/bin/hived"), b"hived", 0o755),
            file_entry(format!("{top}/bin/hive-cli"), b"hive-cli", 0o755),
            file_entry(evil_name.clone(), b"evil", 0o644),
        ]);
        let asset = format!("hive-{version}-linux-x86_64.tar.gz");
        let sums = sums_for(&tarball, &asset);
        let server = server_for_release("v0.3.0", version, Some(tarball.clone()), Some(sums));
        let prefix = TempDir::new().expect("prefix");
        write_old_prefix(prefix.path());
        let result = check_latest("0.2.0", server.base()).expect("check");
        let err = install_release(server.base(), &result, prefix.path()).expect_err("unsafe tar");
        assert!(
            matches!(err, UpdateError::UnsafeEntry { .. }),
            "got {err:?}"
        );
        assert_old_prefix_intact(prefix.path());
        assert!(!Path::new(&evil_absolute).exists());
    }

    let unpack = TempDir::new().expect("unpack");
    let destination = unpack.path().join("out");
    let top = format!("hive-{version}");
    let malicious = build_tar(&[file_entry(format!("{top}/../escaped.txt"), b"evil", 0o644)]);
    let err = extract_tarball(&malicious, version, &destination).expect_err("dotdot");
    assert!(
        matches!(err, UpdateError::UnsafeEntry { .. }),
        "got {err:?}"
    );
    assert!(!unpack.path().join("escaped.txt").exists());
    assert!(!destination.join("escaped.txt").exists());
}

#[test]
fn symlink_and_missing_required_file_are_rejected() {
    let version = "0.3.0";
    let top = format!("hive-{version}");
    let asset = format!("hive-{version}-linux-x86_64.tar.gz");
    let symlink_tar = build_tar(&[
        dir_entry(top.clone()),
        symlink_entry(format!("{top}/bin/hive"), "/bin/sh"),
        file_entry(format!("{top}/bin/hived"), b"hived", 0o755),
        file_entry(format!("{top}/bin/hive-cli"), b"hive-cli", 0o755),
    ]);
    let sums = sums_for(&symlink_tar, &asset);
    let server = server_for_release("v0.3.0", version, Some(symlink_tar), Some(sums));
    let prefix = TempDir::new().expect("prefix");
    write_old_prefix(prefix.path());
    let result = check_latest("0.2.0", server.base()).expect("check");
    let err = install_release(server.base(), &result, prefix.path()).expect_err("symlink");
    assert!(
        matches!(err, UpdateError::UnsafeEntry { .. }),
        "got {err:?}"
    );
    assert_old_prefix_intact(prefix.path());

    let missing_tar = build_tar(&[
        dir_entry(top.clone()),
        file_entry(format!("{top}/bin/hive"), b"hive", 0o755),
        file_entry(format!("{top}/bin/hived"), b"hived", 0o755),
    ]);
    let sums = sums_for(&missing_tar, &asset);
    let server = server_for_release("v0.3.0", version, Some(missing_tar), Some(sums));
    let result = check_latest("0.2.0", server.base()).expect("check");
    let err = install_release(server.base(), &result, prefix.path()).expect_err("missing bin");
    assert!(
        matches!(err, UpdateError::MissingFile { .. }),
        "got {err:?}"
    );
    assert_old_prefix_intact(prefix.path());
}

#[test]
fn archive_exceeding_size_limit_is_rejected() {
    let version = "0.3.0";
    let top = format!("hive-{version}");
    let mut header = Header::new_gnu();
    header.set_size(MAX_ARCHIVE_BYTES + 1);
    header.set_mode(0o755);
    header.set_entry_type(EntryType::Regular);
    let path = format!("{top}/bin/hive");
    {
        let old = header.as_old_mut();
        old.name[..path.len()].copy_from_slice(path.as_bytes());
    }
    header.set_cksum();
    let mut raw = Vec::new();
    raw.extend_from_slice(header.as_bytes());
    raw.extend_from_slice(&[0u8; 1024]);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).expect("write tar header");
    let tarball = encoder.finish().expect("finish gzip");
    let destination = TempDir::new().expect("unpack");
    let err = extract_tarball(&tarball, version, destination.path()).expect_err("too large");
    assert!(matches!(err, UpdateError::TooLarge { .. }), "got {err:?}");
}

#[test]
fn permission_denied_is_reported_and_prefix_is_untouched() {
    let version = "0.3.0";
    let unpack = TempDir::new().expect("unpack");
    let extracted = extract_tarball(&good_release_tarball(version), version, unpack.path())
        .expect("extract fixture");
    let locked = TempDir::new().expect("locked");
    let locked_root = locked.path().to_path_buf();
    fs::set_permissions(&locked_root, fs::Permissions::from_mode(0o555))
        .expect("chmod locked root");
    let probe = locked_root.join(".probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        let _ = fs::set_permissions(&locked_root, fs::Permissions::from_mode(0o755));
        eprintln!("running as root; skipping permission-denied check");
        return;
    }
    let prefix = locked_root.join("usr");
    let err = install(&extracted, &prefix).expect_err("read-only parent");
    let _ = fs::set_permissions(&locked_root, fs::Permissions::from_mode(0o755));
    assert!(
        matches!(err, UpdateError::PermissionDenied { .. }),
        "got {err:?}"
    );
    assert!(!prefix.exists());
    assert!(fs::read_dir(&locked_root)
        .expect("read locked root")
        .next()
        .is_none());
}
