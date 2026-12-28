//! Offline tests for the GUI update notice: background check, topbar pill, update dialog,
//! settings block and overlay invariants.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hive_core::Config;
use hive_ui::app::{App, Message};
use hive_ui::i18n;
use hive_ui::select::SelectKind;
use hive_ui::updater::UpdateState;
use iced::advanced::widget::{Id as WidgetId, Operation, Tree};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};
use serde_json::json;

type Routes = HashMap<String, (u16, Vec<u8>)>;

const RELEASE_PATH: &str = "/repos/Klomanton/hive/releases/latest";

struct MockServer {
    addr: SocketAddr,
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
                        thread_requests.fetch_add(1, Ordering::SeqCst);
                        if !delay.is_zero() {
                            thread::sleep(delay);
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
        let _ = self.addr;
    }
}

fn release_body(tag: &str, version: &str, base: &str) -> Vec<u8> {
    let tarball = format!("hive-{version}-linux-x86_64.tar.gz");
    serde_json::to_vec(&json!({
        "tag_name": tag,
        "assets": [
            {
                "name": tarball,
                "browser_download_url": format!("{base}/download/{tarball}"),
            },
            {
                "name": "SHA256SUMS",
                "browser_download_url": format!("{base}/download/SHA256SUMS"),
            },
        ],
    }))
    .expect("release json")
}

fn release_server(tag: &str, version: &str) -> MockServer {
    let tag = tag.to_owned();
    let version = version.to_owned();
    MockServer::start(move |base| {
        let mut routes = Routes::new();
        routes.insert(
            RELEASE_PATH.to_owned(),
            (200, release_body(&tag, &version, base)),
        );
        routes
    })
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
        if Instant::now() >= deadline {
            return state;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn available_app(server: &MockServer) -> App {
    let mut app = App::local(config()).with_update_api_base(server.base());
    app.start_update_check();
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: "9.9.9".to_owned()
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

fn ctrl_k() -> Message {
    let key = Key::Character("k".into());
    Message::Keyboard(KeyEvent::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(Code::KeyK),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    })
}

/// Collects the text of every text widget in a laid-out element tree.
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

fn render_nodes(element: iced::Element<'_, Message>) -> usize {
    fn count_nodes(tree: &Tree) -> usize {
        1 + tree.children.iter().map(count_nodes).sum::<usize>()
    }
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

fn assert_contains(texts: &[String], expected: &str) {
    assert!(
        texts.iter().any(|text| text == expected),
        "expected rendered text {expected:?} in {texts:?}"
    );
}

fn assert_not_contains(texts: &[String], unexpected: &str) {
    assert!(
        !texts.iter().any(|text| text == unexpected),
        "unexpected rendered text {unexpected:?} in {texts:?}"
    );
}

#[test]
fn test_constructors_do_not_start_update_check() {
    let mut app = App::local(config());
    assert_eq!(app.update_state(), &UpdateState::Idle);
    let _ = app.update(Message::Tick);
    assert_eq!(app.update_state(), &UpdateState::Idle);

    let config_file = tempfile::tempdir()
        .expect("tempdir")
        .path()
        .join("config.toml");
    let mut file_app = App::with_config_file(config(), config_file);
    assert_eq!(file_app.update_state(), &UpdateState::Idle);
    let _ = file_app.update(Message::Tick);
    assert_eq!(file_app.update_state(), &UpdateState::Idle);
}

#[test]
fn available_update_shows_pill_and_opens_update_dialog() {
    let server = release_server("v9.9.9", "9.9.9");
    let mut app = available_app(&server);

    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_chip("9.9.9"));
    assert_not_contains(&texts, "hive-cli update");

    let _ = app.update(Message::OpenUpdateDialog);
    assert!(app.update_dialog_open());
    assert!(app.overlay_open());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, i18n::update_dialog_title());
    assert_contains(
        &texts,
        &i18n::update_dialog_body("9.9.9", hive_core::VERSION),
    );
    assert_contains(&texts, i18n::update_dialog_instruction());
    assert_contains(&texts, "hive-cli update");
    assert_contains(&texts, i18n::update_dialog_explanation());
    assert_contains(&texts, i18n::update_release_notes());
    assert_contains(&texts, i18n::update_close());
    assert!(render_nodes(app.view()) > 0);

    let _ = app.update(Message::CloseUpdateDialog);
    assert!(!app.update_dialog_open());
    assert!(!app.overlay_open());
    assert_eq!(
        app.update_state(),
        &UpdateState::Available {
            latest: "9.9.9".to_owned()
        }
    );
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_chip("9.9.9"));
}

#[test]
fn up_to_date_has_no_pill_and_does_not_open_dialog() {
    let server = release_server("v0.0.1", "0.0.1");
    let mut app = App::local(config()).with_update_api_base(server.base());
    app.start_update_check();
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::UpToDate {
            latest: "0.0.1".to_owned()
        }
    );
    assert_eq!(app.update_state(), &state);
    let texts = rendered_texts(app.view());
    assert_not_contains(&texts, &i18n::update_chip("0.0.1"));
    assert_not_contains(&texts, &i18n::update_chip("9.9.9"));

    let _ = app.update(Message::OpenUpdateDialog);
    assert!(!app.update_dialog_open());
    assert!(!app.overlay_open());
    assert_not_contains(&rendered_texts(app.view()), "hive-cli update");
}

#[test]
fn failed_check_is_silent_and_never_fills_status_or_error_details() {
    let server_500 = MockServer::start(|_| {
        let mut routes = Routes::new();
        routes.insert(RELEASE_PATH.to_owned(), (500, b"boom".to_vec()));
        routes
    });
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind unused port");
    let unused_addr = listener.local_addr().expect("unused addr");
    drop(listener);
    let unavailable_base = format!("http://{unused_addr}");

    for base in [server_500.base().to_owned(), unavailable_base] {
        let mut app = App::local(config()).with_update_api_base(base);
        app.start_update_check();
        let state = pump_until_not_checking(&mut app);
        assert_eq!(state, UpdateState::Failed);
        assert_eq!(app.update_state(), &UpdateState::Failed);
        assert!(app.status().is_none(), "status must stay empty");
        assert!(
            app.error_details().is_none(),
            "error details must stay empty"
        );
        let texts = rendered_texts(app.view());
        assert_not_contains(&texts, &i18n::update_chip("9.9.9"));
        assert!(!app.overlay_open());
        let _ = app.update(Message::OpenUpdateDialog);
        assert!(!app.update_dialog_open());
        assert!(render_nodes(app.view()) > 0);
    }
}

#[test]
fn settings_shows_version_and_check_button_and_starts_check() {
    let server = release_server("v9.9.9", "9.9.9");
    let mut app = App::local(config()).with_update_api_base(server.base());
    let _ = app.update(Message::OpenSettings);
    assert!(app.settings_open());

    let texts = rendered_texts(app.view());
    assert_contains(&texts, i18n::settings_updates_title());
    assert_contains(&texts, &i18n::settings_version(hive_core::VERSION));
    assert_contains(&texts, i18n::update_check_button());
    assert!(!texts
        .iter()
        .any(|text| text == i18n::update_status_checking()));

    let _ = app.update(Message::CheckUpdates);
    assert_eq!(app.update_state(), &UpdateState::Checking);
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: "9.9.9".to_owned()
        }
    );
    assert!(app.settings_open());
    let texts = rendered_texts(app.view());
    assert_contains(&texts, &i18n::update_status_available("9.9.9"));
    assert_contains(&texts, i18n::update_check_button());
}

#[test]
fn update_dialog_closes_on_escape_and_overlays_replace_each_other() {
    let server = release_server("v9.9.9", "9.9.9");
    let mut app = available_app(&server);
    let base_nodes = render_nodes(app.view());

    // Esc closes the update dialog without changing the available state or the pill.
    let _ = app.update(Message::OpenUpdateDialog);
    assert!(app.update_dialog_open());
    assert!(render_nodes(app.view()) > base_nodes);
    let _ = app.update(escape());
    assert!(!app.update_dialog_open());
    assert!(!app.overlay_open());
    assert_eq!(render_nodes(app.view()), base_nodes);
    assert_eq!(
        app.update_state(),
        &UpdateState::Available {
            latest: "9.9.9".to_owned()
        }
    );

    // Opening the update dialog replaces settings; Esc leaves nothing stacked underneath.
    let _ = app.update(Message::OpenSettings);
    assert!(app.settings_open());
    let _ = app.update(Message::OpenUpdateDialog);
    assert!(app.update_dialog_open());
    assert!(!app.settings_open());
    let _ = app.update(escape());
    assert!(!app.update_dialog_open());
    assert!(!app.settings_open());
    assert!(!app.overlay_open());

    // Opening settings or a select replaces the update dialog.
    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::OpenSettings);
    assert!(app.settings_open());
    assert!(!app.update_dialog_open());
    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    assert!(app.select().is_some());
    assert!(!app.update_dialog_open());
    let _ = app.update(escape());
    assert!(app.select().is_none());
    assert!(!app.overlay_open());

    // Open select -> update dialog replaces select; Esc closes only the dialog.
    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    let _ = app.update(Message::OpenUpdateDialog);
    assert!(app.update_dialog_open());
    assert!(app.select().is_none());
    let _ = app.update(escape());
    assert!(!app.update_dialog_open());
    assert!(app.select().is_none());
    assert!(!app.overlay_open());

    // Ctrl+K is blocked by the update dialog just like the other modal settings dialogs.
    let _ = app.update(Message::OpenUpdateDialog);
    let _ = app.update(ctrl_k());
    assert!(app.update_dialog_open());
    assert!(!app.command_palette_open());
    let _ = app.update(Message::CloseUpdateDialog);
    assert!(!app.overlay_open());
}

#[test]
fn repeated_start_while_checking_is_ignored() {
    let server = MockServer::start_delayed(Duration::from_millis(250), move |base| {
        let mut routes = Routes::new();
        routes.insert(
            RELEASE_PATH.to_owned(),
            (200, release_body("v9.9.9", "9.9.9", base)),
        );
        routes
    });
    let mut app = App::local(config()).with_update_api_base(server.base());
    app.start_update_check();
    assert_eq!(app.update_state(), &UpdateState::Checking);
    app.start_update_check();
    assert_eq!(app.update_state(), &UpdateState::Checking);
    let state = pump_until_not_checking(&mut app);
    assert_eq!(
        state,
        UpdateState::Available {
            latest: "9.9.9".to_owned()
        }
    );
    assert_eq!(
        server.requests(),
        1,
        "second start while checking must be ignored"
    );
}
