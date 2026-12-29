//! Offline tests for GUI-driven updates: download/verify/install into a temp prefix,
//! progress and error states, dialog invariants and the Settings updates block.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flate2::write::GzEncoder;
use flate2::Compression;
use hive_core::Config;
use hive_testkit::SandboxEnv;
use hive_ui::app::{App, Message};
use hive_ui::i18n;
use hive_ui::updater::{InstallPhase, UpdateState};
use iced::advanced::widget::{Id as WidgetId, Operation};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};
use serde_json::json;
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};

type Routes = HashMap<String, (u16, Vec<u8>)>;

const RELEASE_PATH: &str = "/repos/Klomanton/hive/releases/latest";
const VERSION: &str = "9.9.9";

struct MockServer {
    base: String,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockServer {
    fn start(build: impl FnOnce(&str) -> Routes) -> Self {
        Self::start_delayed(Duration::ZERO, build)
    }

    fn start_delayed(delay: Duration, build: impl FnOnce(&str) -> Routes) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        let routes = Arc::new(Mutex::new(build(&base)));
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_routes = Arc::clone(&routes);
        let thread_requests = Arc::clone(&requests);
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let routes = Arc::clone(&thread_routes);
                        let requests = Arc::clone(&thread_requests);
                        let _ = thread::spawn(move || {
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
                            let first = text.lines().next().unwrap_or("");
                            let path = first
                                .split_whitespace()
                                .nth(1)
                                .unwrap_or("/")
                                .split('?')
                                .next()
                                .unwrap_or("/")
                                .to_owned();
                            requests.fetch_add(1, Ordering::SeqCst);
                            if !delay.is_zero() && path.starts_with("/download/") {
                                thread::sleep(delay);
                            }
                            let (status, body) = routes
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
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn base(&self) -> &str {
        &self.base
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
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

fn fake_tarball(version: &str) -> Vec<u8> {
    let top = format!("hive-{version}");
    let encoder = GzEncoder::new(Vec::new(), Compression::fast());
    let mut builder = Builder::new(encoder);
    let entries: [(&str, &[u8], u32); 6] = [
        ("bin/hive", b"new-hive", 0o755),
        ("bin/hived", b"new-hived", 0o755),
        ("bin/hive-cli", b"new-hive-cli", 0o755),
        (
            "lib/systemd/user/hived.service",
            b"[Unit]\nDescription=hive\n\n[Service]\nExecStart=/usr/bin/hived\n",
            0o644,
        ),
        (
            "share/applications/hive.desktop",
            b"[Desktop Entry]\nType=Application\nName=Hive\nExec=hive\n",
            0o644,
        ),
        (
            "share/icons/hicolor/scalable/apps/hive.svg",
            b"<svg/>",
            0o644,
        ),
    ];
    for (relative, data, mode) in entries {
        let mut header = Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_entry_type(EntryType::Regular);
        header.set_cksum();
        let path = format!("{top}/{relative}");
        builder
            .append_data(&mut header, path, data)
            .expect("append tar entry");
    }
    let encoder = builder.into_inner().expect("finish tar builder");
    encoder.finish().expect("finish gzip")
}

fn release_routes(tag: &str, version: &str, base: &str, corrupt_sums: bool) -> Routes {
    let tarball = fake_tarball(version);
    let tarball_name = format!("hive-{version}-linux-x86_64.tar.gz");
    let checksum = if corrupt_sums {
        "0".repeat(64)
    } else {
        sha256_hex(&tarball)
    };
    let sums = format!("{checksum}  {tarball_name}\n");
    let mut routes = Routes::new();
    let body = serde_json::to_vec(&json!({
        "tag_name": tag,
        "assets": [
            {
                "name": tarball_name,
                "browser_download_url": format!("{base}/download/{tarball_name}"),
            },
            {
                "name": "SHA256SUMS",
                "browser_download_url": format!("{base}/download/SHA256SUMS"),
            },
        ],
    }))
    .expect("release json");
    routes.insert(RELEASE_PATH.to_owned(), (200, body));
    routes.insert(format!("/download/{tarball_name}"), (200, tarball));
    routes.insert("/download/SHA256SUMS".to_owned(), (200, sums.into_bytes()));
    routes
}

fn release_server(tag: &str, version: &str) -> MockServer {
    let tag = tag.to_owned();
    let version = version.to_owned();
    MockServer::start(move |base| release_routes(&tag, &version, base, false))
}

fn corrupt_sums_server(tag: &str, version: &str) -> MockServer {
    let tag = tag.to_owned();
    let version = version.to_owned();
    MockServer::start(move |base| release_routes(&tag, &version, base, true))
}

fn config() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
}

fn pump_until_not_checking(app: &mut App) -> UpdateState {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let _ = app.update(Message::Tick);
        let state = app.update_state().clone();
        if !matches!(state, UpdateState::Checking) {
            return state;
        }
        assert!(Instant::now() < deadline, "update check did not finish");
        thread::sleep(Duration::from_millis(10));
    }
}

fn pump_until_not_installing(app: &mut App) -> UpdateState {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let _ = app.update(Message::Tick);
        let state = app.update_state().clone();
        if !matches!(state, UpdateState::Installing { .. }) {
            return state;
        }
        assert!(Instant::now() < deadline, "update install did not finish");
        thread::sleep(Duration::from_millis(10));
    }
}

fn available_app(server: &MockServer, prefix: impl Into<std::path::PathBuf>) -> App {
    let mut app = App::local(config())
        .with_update_api_base(server.base())
        .with_update_prefix(prefix);
    app.start_update_check();
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: VERSION.to_owned()
        }
    );
    app
}

fn escape() -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: Physical::Code(Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

struct CollectText {
    texts: Vec<String>,
}

impl Operation for CollectText {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&WidgetId>, _bounds: iced::Rectangle, text: &str) {
        self.texts.push(text.to_owned());
    }
}

fn rendered_texts(element: iced::Element<'_, Message>) -> Vec<String> {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            element,
            iced::Size::new(1280.0, 800.0),
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut collect = CollectText { texts: Vec::new() };
    interface.operate(&renderer, &mut collect);
    collect.texts
}

fn assert_contains(texts: &[String], expected: &str) {
    assert!(
        texts.iter().any(|text| text == expected),
        "expected rendered text {expected:?} in {texts:?}"
    );
}

#[test]
fn successful_install_writes_user_layout_and_shows_restart_action() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let prefix = prefix_dir.path().to_path_buf();
    let server = release_server("v9.9.9", VERSION);
    let mut app = available_app(&server, &prefix);

    let _ = app.update(Message::OpenUpdateDialog);
    assert!(app.update_dialog_open());
    let _ = app.update(Message::InstallUpdate);
    let state = pump_until_not_installing(&mut app);
    assert_eq!(
        state,
        UpdateState::Installed {
            latest: VERSION.to_owned()
        }
    );
    assert!(app.update_dialog_open());

    for name in ["hive", "hived", "hive-cli"] {
        let path = prefix.join("bin").join(name);
        assert!(
            path.is_file(),
            "missing installed binary {}",
            path.display()
        );
    }
    let unit_path = prefix.join("share/systemd/user/hived.service");
    let unit = fs::read_to_string(&unit_path).expect("read installed unit");
    let expected_exec = format!("ExecStart={}", prefix.join("bin/hived").display());
    assert!(
        unit.contains(&expected_exec),
        "unit should contain {expected_exec:?}: {unit:?}"
    );
    let desktop_path = prefix.join("share/applications/hive.desktop");
    let desktop = fs::read_to_string(&desktop_path).expect("read installed desktop file");
    let expected_desktop_exec = format!("Exec={}", prefix.join("bin/hive").display());
    assert!(
        desktop.contains(&expected_desktop_exec),
        "desktop file should contain {expected_desktop_exec:?}: {desktop:?}"
    );
    let icon_path = prefix.join("share/icons/hicolor/scalable/apps/hive.svg");
    assert!(icon_path.is_file(), "missing icon {}", icon_path.display());
    assert!(
        !prefix.join("lib/systemd/user").exists(),
        "user layout must not write lib/systemd/user"
    );

    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_installed_body(VERSION));
    assert_contains(&texts, i18n::update_restart_button());
    assert_contains(&texts, i18n::update_close());
}

#[test]
fn checksum_mismatch_reports_failure_and_esc_closes_dialog() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let server = corrupt_sums_server("v9.9.9", VERSION);
    let mut app = available_app(&server, prefix_dir.path());

    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    let state = pump_until_not_installing(&mut app);
    let message = match &state {
        UpdateState::InstallFailed { latest, message } => {
            assert_eq!(latest, VERSION);
            assert!(
                !message.trim().is_empty(),
                "failure message must be readable"
            );
            assert!(
                message.to_ascii_lowercase().contains("checksum"),
                "unexpected failure message: {message}"
            );
            message.clone()
        }
        other => panic!("expected InstallFailed, got {other:?}"),
    };
    assert_eq!(app.update_state(), &state);
    assert!(app.update_dialog_open());

    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_install_failed_body(&message));
    assert_contains(&texts, i18n::update_retry_button());

    let _ = app.update(escape());
    assert!(!app.update_dialog_open());
    assert!(!app.overlay_open());
    assert_eq!(app.update_state(), &state);
}

#[test]
fn duplicate_install_and_dismiss_are_ignored_while_installing() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let tag = "v9.9.9".to_owned();
    let version = VERSION.to_owned();
    let server = MockServer::start_delayed(Duration::from_millis(400), move |base| {
        release_routes(&tag, &version, base, false)
    });
    let mut app = available_app(&server, prefix_dir.path());

    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    assert_eq!(
        app.update_state(),
        &UpdateState::Installing {
            latest: VERSION.to_owned(),
            phase: InstallPhase::Downloading
        }
    );

    // Wait until the download phase has started its first asset request.
    let deadline = Instant::now() + Duration::from_secs(5);
    while server.requests() < 2 {
        let _ = app.update(Message::Tick);
        assert!(
            Instant::now() < deadline,
            "install did not start downloading"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let before_state = app.update_state().clone();
    let before_requests = server.requests();

    let _ = app.update(Message::InstallUpdate);
    thread::sleep(Duration::from_millis(50));
    let _ = app.update(Message::Tick);
    assert_eq!(app.update_state(), &before_state);
    assert_eq!(
        server.requests(),
        before_requests,
        "duplicate InstallUpdate must not start a second download"
    );

    let _ = app.update(escape());
    assert!(app.update_dialog_open(), "Esc must not close mid-install");
    let _ = app.update(Message::CloseUpdateDialog);
    assert!(
        app.update_dialog_open(),
        "CloseUpdateDialog must not close mid-install"
    );
    assert!(app.overlay_open());

    let state = pump_until_not_installing(&mut app);
    assert_eq!(
        state,
        UpdateState::Installed {
            latest: VERSION.to_owned()
        }
    );
    assert!(app.update_dialog_open());
    let _ = app.update(Message::CloseUpdateDialog);
    assert!(!app.update_dialog_open());
    assert!(!app.overlay_open());
}

#[test]
fn install_is_ignored_when_idle_or_up_to_date() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let idle_server = release_server("v9.9.9", VERSION);
    let mut idle = App::local(config())
        .with_update_api_base(idle_server.base())
        .with_update_prefix(prefix_dir.path());
    let _ = idle.update(Message::InstallUpdate);
    assert_eq!(idle.update_state(), &UpdateState::Idle);
    assert_eq!(idle_server.requests(), 0);
    assert!(!idle.update_dialog_open());

    let up_server = release_server("v0.0.1", "0.0.1");
    let mut up_to_date = App::local(config())
        .with_update_api_base(up_server.base())
        .with_update_prefix(prefix_dir.path());
    up_to_date.start_update_check();
    let state = pump_until_not_checking(&mut up_to_date);
    assert_eq!(
        state,
        UpdateState::UpToDate {
            latest: "0.0.1".to_owned()
        }
    );
    let before = up_server.requests();
    let _ = up_to_date.update(Message::InstallUpdate);
    assert_eq!(up_to_date.update_state(), &state);
    assert_eq!(up_server.requests(), before);
    assert!(!up_to_date.update_dialog_open());
}

#[test]
fn install_with_socket_but_no_daemon_skips_restart_and_succeeds() {
    let _env = SandboxEnv::new();
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let socket = prefix_dir.path().join("missing.sock");
    let server = release_server("v9.9.9", VERSION);
    let mut app = App::with_socket(socket, config())
        .with_update_api_base(server.base())
        .with_update_prefix(prefix_dir.path());
    app.start_update_check();
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: VERSION.to_owned()
        }
    );

    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    let state = pump_until_not_installing(&mut app);
    assert_eq!(
        state,
        UpdateState::Installed {
            latest: VERSION.to_owned()
        }
    );
    assert!(prefix_dir.path().join("bin/hived").is_file());
}

#[test]
fn settings_shows_install_and_retry_buttons_and_status_texts() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let tag = "v9.9.9".to_owned();
    let version = VERSION.to_owned();
    let server = MockServer::start_delayed(Duration::from_millis(400), move |base| {
        release_routes(&tag, &version, base, false)
    });
    let mut app = available_app(&server, prefix_dir.path());
    let _ = app.update(Message::OpenSettings);
    assert!(
        !app.update_dialog_open(),
        "Settings replaces the update dialog"
    );
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_status_available(VERSION));
    assert_contains(&texts, i18n::update_install_button());
    assert_contains(&texts, i18n::update_check_button());

    // Starting the install from Settings opens the update dialog and shows progress; while
    // Installing the dialog cannot be dismissed even after Settings itself is closed.
    let _ = app.update(Message::InstallUpdate);
    assert!(
        app.update_dialog_open(),
        "install from Settings opens the dialog"
    );
    assert!(matches!(app.update_state(), UpdateState::Installing { .. }));
    wait_for_downloads(&mut app, &server);
    let installing = app.update_state().clone();
    let _ = app.update(Message::CloseUpdateDialog);
    assert!(
        app.update_dialog_open(),
        "CloseUpdateDialog must not close mid-install started from Settings"
    );
    let _ = app.update(escape());
    assert!(
        !app.settings_open(),
        "Esc closes the Settings overlay first"
    );
    assert!(app.update_dialog_open());
    let _ = app.update(escape());
    assert!(
        app.update_dialog_open(),
        "Esc must not close the modal install dialog mid-install"
    );
    assert_eq!(app.update_state(), &installing);

    let state = pump_until_not_installing(&mut app);
    assert_eq!(
        state,
        UpdateState::Installed {
            latest: VERSION.to_owned()
        }
    );
    assert!(app.update_dialog_open());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_installed_body(VERSION));
    assert_contains(&texts, i18n::update_restart_button());
    assert_contains(&texts, i18n::update_close());

    // Reopen Settings after the install: the Settings block shows the installed status.
    let _ = app.update(Message::OpenSettings);
    assert!(!app.update_dialog_open());
    assert_contains(
        &rendered_texts(app.view()),
        &i18n::update_status_installed(VERSION),
    );

    let fail_dir = tempfile::tempdir().expect("fail prefix tempdir");
    let fail_server = corrupt_sums_server("v9.9.9", VERSION);
    let mut fail_app = available_app(&fail_server, fail_dir.path());
    let _ = fail_app.update(Message::OpenSettings);
    let _ = fail_app.update(Message::InstallUpdate);
    assert!(fail_app.update_dialog_open());
    let state = pump_until_not_installing(&mut fail_app);
    assert!(matches!(state, UpdateState::InstallFailed { .. }));
    assert!(fail_app.settings_open());
    assert!(fail_app.update_dialog_open());
    let message = match &state {
        UpdateState::InstallFailed { message, .. } => message.clone(),
        other => panic!("expected InstallFailed, got {other:?}"),
    };
    let texts = rendered_texts(fail_app.view());
    assert_contains(&texts, i18n::update_status_install_failed());
    assert_contains(&texts, i18n::update_retry_button());
    assert_contains(&texts, &i18n::update_install_failed_body(&message));
}

fn wait_for_downloads(app: &mut App, server: &MockServer) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while server.requests() < 2 {
        let _ = app.update(Message::Tick);
        assert!(
            Instant::now() < deadline,
            "install did not start downloading"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn check_updates_is_ignored_while_installing_and_install_still_succeeds() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let tag = "v9.9.9".to_owned();
    let version = VERSION.to_owned();
    let server = MockServer::start_delayed(Duration::from_millis(400), move |base| {
        release_routes(&tag, &version, base, false)
    });
    let mut app = available_app(&server, prefix_dir.path());

    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    assert!(matches!(app.update_state(), UpdateState::Installing { .. }));
    wait_for_downloads(&mut app, &server);
    let before_state = app.update_state().clone();
    let before_requests = server.requests();

    // A check request during an install must be a no-op: no state change, no new check request,
    // and the modal install dialog stays open and undismissable.
    let _ = app.update(Message::CheckUpdates);
    app.start_update_check();
    thread::sleep(Duration::from_millis(50));
    let _ = app.update(Message::Tick);
    assert_eq!(
        app.update_state(),
        &before_state,
        "CheckUpdates must not clobber an install in flight"
    );
    assert!(matches!(app.update_state(), UpdateState::Installing { .. }));
    assert_eq!(
        server.requests(),
        before_requests,
        "CheckUpdates during an install must not send a check request"
    );
    assert!(app.update_dialog_open(), "install dialog must stay open");

    let _ = app.update(escape());
    assert!(
        app.update_dialog_open(),
        "Esc must not close the dialog mid-install"
    );
    assert_eq!(app.update_state(), &before_state);

    let state = pump_until_not_installing(&mut app);
    assert_eq!(
        state,
        UpdateState::Installed {
            latest: VERSION.to_owned()
        }
    );
    assert!(app.update_dialog_open());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_installed_body(VERSION));
}

#[test]
fn check_updates_is_ignored_while_installing_and_failure_keeps_message() {
    let prefix_dir = tempfile::tempdir().expect("prefix tempdir");
    let tag = "v9.9.9".to_owned();
    let version = VERSION.to_owned();
    let server = MockServer::start_delayed(Duration::from_millis(400), move |base| {
        release_routes(&tag, &version, base, true)
    });
    let mut app = available_app(&server, prefix_dir.path());

    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    assert!(matches!(app.update_state(), UpdateState::Installing { .. }));
    wait_for_downloads(&mut app, &server);
    let before_state = app.update_state().clone();
    let before_requests = server.requests();

    let _ = app.update(Message::CheckUpdates);
    app.start_update_check();
    thread::sleep(Duration::from_millis(50));
    let _ = app.update(Message::Tick);
    assert_eq!(
        app.update_state(),
        &before_state,
        "CheckUpdates must not clobber a failing install in flight"
    );
    assert_eq!(
        server.requests(),
        before_requests,
        "CheckUpdates during an install must not send a check request"
    );
    let _ = app.update(escape());
    assert!(app.update_dialog_open());

    let state = pump_until_not_installing(&mut app);
    match &state {
        UpdateState::InstallFailed { latest, message } => {
            assert_eq!(latest, VERSION);
            assert!(
                !message.trim().is_empty(),
                "failure message must be readable"
            );
            assert!(
                message.to_ascii_lowercase().contains("checksum"),
                "unexpected failure message: {message}"
            );
        }
        other => panic!("expected InstallFailed, got {other:?}"),
    }
    assert!(app.update_dialog_open());
    let texts = rendered_texts(app.view());
    if let UpdateState::InstallFailed { message, .. } = &state {
        assert_contains(&texts, &i18n::update_install_failed_body(message));
    }
}

#[test]
fn install_without_user_prefix_fails_with_readable_message() {
    let server = release_server("v9.9.9", VERSION);
    // No `with_update_prefix`: the test constructor has no user prefix, like `App::new` without
    // `HOME`. InstallUpdate must fail cleanly instead of installing into a relative `.local`.
    let mut app = App::local(config()).with_update_api_base(server.base());
    app.start_update_check();
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: VERSION.to_owned()
        }
    );
    let before = server.requests();
    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::InstallUpdate);
    let state = app.update_state().clone();
    match state {
        UpdateState::InstallFailed { latest, message } => {
            assert_eq!(latest, VERSION);
            assert_eq!(message, i18n::update_home_missing());
            assert!(!message.trim().is_empty());
        }
        other => panic!("expected InstallFailed, got {other:?}"),
    }
    assert_eq!(
        server.requests(),
        before,
        "a missing prefix must fail before downloading anything"
    );
    assert!(app.update_dialog_open(), "failure dialog stays visible");
    let texts = rendered_texts(app.view());
    assert_contains(
        &texts,
        &i18n::update_install_failed_body(i18n::update_home_missing()),
    );
}

#[test]
fn new_update_messages_are_translated_in_both_languages() {
    for name in ["update_restart_failed_template", "update_home_missing"] {
        let (_, english, russian) = i18n::ALL_MESSAGES
            .iter()
            .find(|(entry, _, _)| *entry == name)
            .unwrap_or_else(|| panic!("missing i18n message {name}"));
        assert!(!english.trim().is_empty(), "{name}: empty English text");
        assert!(!russian.trim().is_empty(), "{name}: empty Russian text");
        assert_ne!(english, russian, "{name}: Russian must be translated");
    }
    let rendered = i18n::update_restart_failed("boom");
    assert!(rendered.contains("boom"), "template not filled: {rendered}");
    assert!(
        !i18n::update_home_missing().trim().is_empty(),
        "home-missing message must not be empty"
    );
}
