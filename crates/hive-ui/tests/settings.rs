//! Settings window tests: draft validation, option loading, modal flow, config persistence and
//! new-session defaults passed to the daemon.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, Language, ThemePreset};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::app::{App, Message};
use hive_ui::client::DaemonClient;
use hive_ui::i18n;
use hive_ui::settings::{
    load_model_options, load_preset_options, parse_model_options, parse_preset_options,
    SettingsDraft,
};
use iced::advanced::widget::operation::TextInput as TextInputOperation;
use iced::advanced::widget::{Id as WidgetId, Operation, Tree};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};
use iced::theme::Base;

/// Serializes tests in this file because the interface language is process-wide state.
static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Resets the global interface language to English when dropped (even on panic).
struct RestoreLanguage;

impl Drop for RestoreLanguage {
    fn drop(&mut self) {
        i18n::set_language(Language::En);
    }
}

fn lock() -> (MutexGuard<'static, ()>, RestoreLanguage) {
    let guard = TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    i18n::set_language(Language::En);
    (guard, RestoreLanguage)
}

fn key_event(key: Key, named: Named, code: Code) -> Message {
    Message::Keyboard(KeyEvent::KeyPressed {
        key: Key::Named(named),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

fn escape_event() -> Message {
    key_event(Key::Named(Named::Escape), Named::Escape, Code::Escape)
}

fn config_with(model: &str, preset: &str) -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config.general.language = Language::En;
    config.general.default_model = model.to_owned();
    config.general.default_preset = preset.to_owned();
    // Isolate tests from the real `~/.pi/agent` catalog unless a fixture overrides it.
    config.pi.agent_dir = "/nonexistent/hive-settings-test-agent".to_owned();
    config
}

fn with_agent_dir(mut config: Config, agent_dir: &Path) -> Config {
    config.pi.agent_dir = agent_dir.to_string_lossy().into_owned();
    config
}

/// Writes a model/preset catalog fixture into `<dir>/agent` and returns that directory.
fn write_agent_fixture(dir: &Path) -> PathBuf {
    let agent_dir = dir.join("agent");
    std::fs::create_dir_all(&agent_dir).expect("create agent fixture dir");
    std::fs::write(
        agent_dir.join("models-store.json"),
        r#"{
          "beta": {
            "models": [
              {"id": "model-c", "name": "Model C", "provider": "beta", "contextWindow": 1000},
              {"id": "model-a", "name": "Model A"},
              {"id": 42, "name": "non-string id"},
              "not an object",
              {"id": "", "name": "empty id"},
              {"id": "model-a", "name": "duplicate id"}
            ],
            "extra": {"ignored": true}
          },
          "alpha": {
            "models": [
              {"id": "model-b", "name": "Model B", "provider": "override-provider"},
              {"id": "model-a", "name": "Model A"}
            ]
          },
          "": {"models": [{"id": "orphan"}]}
        }"#,
    )
    .expect("write models-store.json");
    std::fs::write(
        agent_dir.join("presets.json"),
        r#"{
          "planner": {"provider": "alpha", "model": "model-a"},
          "planner-zai": {"provider": "beta", "model": "model-a"}
        }"#,
    )
    .expect("write presets.json");
    agent_dir
}

fn as_strs(options: &[String]) -> Vec<&str> {
    options.iter().map(String::as_str).collect()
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

    fn text_input(
        &mut self,
        _id: Option<&WidgetId>,
        _bounds: iced::Rectangle,
        state: &mut dyn TextInputOperation,
    ) {
        self.texts.push(state.text().to_owned());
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

fn assert_renders(app: &App) {
    let element = app.view();
    let tree = Tree::new(&element);
    assert!(1 + tree.children.len() > 0, "view must render headlessly");
}

fn start_daemon(env: &SandboxEnv) -> (PathBuf, JoinHandle<Result<(), DaemonError>>) {
    let socket_path = env.socket_file();
    let options = hive_daemon::DaemonOptions {
        socket_path: Some(socket_path.clone()),
        db_path: Some(env.db_file()),
        pi_bin: Some(console_binary_path().expect("fake-console binary")),
        pi_extra_args: Vec::new(),
    };
    let handle = std::thread::spawn(move || hive_daemon::run(options));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket_path.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        socket_path.exists(),
        "hived did not create {}",
        socket_path.display()
    );
    (socket_path, handle)
}

fn shutdown_daemon(socket_path: &Path, handle: JoinHandle<Result<(), DaemonError>>) {
    let mut client = DaemonClient::connect(socket_path).expect("connect for shutdown");
    let _ = client.request("daemon.shutdown", serde_json::json!({}));
    let result = handle.join().expect("daemon thread panicked");
    assert!(result.is_ok(), "daemon exited with error: {result:?}");
}

fn serve_stub_connection(stream: UnixStream) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut writer = stream;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let id = request
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let method = request
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let response = match method {
            hive_ipc::METHOD_HELLO => hive_ipc::Response::ok(
                id,
                serde_json::to_value(hive_ipc::HelloResult::current())
                    .expect("serialize HelloResult"),
            ),
            hive_ipc::METHOD_STATE_SNAPSHOT => hive_ipc::Response::ok(
                id,
                serde_json::json!({"seq": 0, "sessions": [], "projects": []}),
            ),
            hive_ipc::METHOD_EVENTS_SUBSCRIBE => hive_ipc::Response::ok(id, serde_json::json!({})),
            _ => {
                hive_ipc::Response::error(id, hive_ipc::IpcError::invalid_request("stub rejection"))
            }
        };
        let Ok(encoded) = hive_ipc::encode_line(&response) else {
            return;
        };
        if writer
            .write_all(encoded.as_bytes())
            .and_then(|_| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

/// Minimal daemon stub: answers the handshake, snapshot and subscribe requests so `App`
/// connects, and rejects every other request (including `settings.apply`).
fn spawn_rejecting_stub_daemon(socket_path: &Path) -> (Arc<AtomicBool>, JoinHandle<()>) {
    let listener = UnixListener::bind(socket_path).expect("bind stub daemon socket");
    listener
        .set_nonblocking(true)
        .expect("set stub listener nonblocking");
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !thread_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    std::thread::spawn(move || serve_stub_connection(stream));
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    (stop, handle)
}

fn stop_stub_daemon(stop: Arc<AtomicBool>, handle: JoinHandle<()>) {
    stop.store(true, Ordering::Relaxed);
    handle.join().expect("stub daemon listener thread");
}

fn add_project(app: &mut App, path: &Path) {
    let _ = app.update(Message::BeginAddProject);
    let _ = app.update(Message::FolderPickerNavigate(path.to_path_buf()));
    let _ = app.update(Message::FolderPickerConfirm);
    assert_eq!(app.selected_project(), Some(path));
}

fn create_session_and_find(app: &mut App, socket_path: &Path) -> hive_core::SessionSummary {
    let before: Vec<String> = app
        .session_tabs()
        .tabs()
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    let _ = app.update(Message::NewSession);
    let created_id = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| !before.contains(&tab.id))
        .expect("new session tab")
        .id
        .clone();
    let mut client = DaemonClient::connect(socket_path).expect("connect for sessions.list");
    client
        .sessions_list()
        .expect("sessions.list")
        .into_iter()
        .find(|summary| summary.id.as_str() == created_id)
        .expect("created session in daemon")
}

#[test]
fn settings_draft_validates_and_applies_trimmed_values() {
    let (_serial, _lang) = lock();

    let mut source = Config::default();
    source.general.language = Language::Ru;
    source.general.default_model = "provider/model-a".to_owned();
    source.general.default_preset = "old-preset".to_owned();
    source.pi.agent_dir = "/nonexistent/hive-settings-test-agent".to_owned();

    let mut draft = SettingsDraft::from_config(&source);
    assert_eq!(draft.language(), Language::Ru);
    assert_eq!(draft.default_model(), "provider/model-a");
    assert_eq!(draft.default_preset(), "old-preset");
    assert_eq!(draft.error(), None);

    draft.set_default_model("   ".to_owned());
    draft.set_default_preset(" planner ".to_owned());
    draft.set_language(Language::En);
    assert!(!draft.validate());
    assert_eq!(draft.error(), Some(i18n::settings_model_required()));

    draft.set_default_model(" provider/model-x ".to_owned());
    assert_eq!(draft.error(), None, "editing must clear the error");
    assert!(draft.validate());
    assert_eq!(draft.error(), None);
    assert_eq!(draft.default_model(), "provider/model-x");
    assert_eq!(draft.default_preset(), "planner");

    let mut target = Config::default();
    draft.apply(&mut target);
    assert_eq!(target.general.language, Language::En);
    assert_eq!(target.general.default_model, "provider/model-x");
    assert_eq!(target.general.default_preset, "planner");

    // `apply` trims on its own as well.
    let mut untrimmed = SettingsDraft::from_config(&source);
    untrimmed.set_default_model("  provider/model-y  ".to_owned());
    untrimmed.set_default_preset("  planner  ".to_owned());
    let mut target = Config::default();
    untrimmed.apply(&mut target);
    assert_eq!(target.general.default_model, "provider/model-y");
    assert_eq!(target.general.default_preset, "planner");
}

#[test]
fn settings_draft_loads_model_and_preset_options_from_agent_dir() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());

    let config = with_agent_dir(
        config_with("override-provider/model-b", "planner"),
        &agent_dir,
    );
    let draft = SettingsDraft::from_config(&config);
    assert_eq!(
        as_strs(draft.model_options()),
        vec![
            "alpha/model-a",
            "beta/model-a",
            "beta/model-c",
            "override-provider/model-b",
        ],
        "duplicates deduplicated, non-string/empty ids skipped, provider override honored"
    );
    assert_eq!(
        as_strs(draft.preset_options()),
        vec!["", "planner", "planner-zai"]
    );

    let config = with_agent_dir(config_with("missing/model-z", "custom-preset"), &agent_dir);
    let draft = SettingsDraft::from_config(&config);
    assert_eq!(
        as_strs(draft.model_options()),
        vec![
            "alpha/model-a",
            "beta/model-a",
            "beta/model-c",
            "missing/model-z",
            "override-provider/model-b",
        ],
        "current model absent from the catalog is still offered, sorted into place"
    );
    assert_eq!(
        as_strs(draft.preset_options()),
        vec!["", "custom-preset", "planner", "planner-zai"],
        "current preset absent from the catalog is still offered"
    );
}

#[test]
fn settings_options_fall_back_when_catalog_files_are_missing_or_invalid() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing-agent");

    let config = with_agent_dir(config_with("provider/model-z", "custom-preset"), &missing);
    let draft = SettingsDraft::from_config(&config);
    assert_eq!(as_strs(draft.model_options()), vec!["provider/model-z"]);
    assert_eq!(as_strs(draft.preset_options()), vec!["", "custom-preset"]);

    let invalid = dir.path().join("invalid-agent");
    std::fs::create_dir_all(&invalid).expect("create invalid fixture dir");
    std::fs::write(invalid.join("models-store.json"), "{ not json").expect("write invalid json");
    std::fs::write(invalid.join("presets.json"), "[]").expect("write wrong shape json");
    let config = with_agent_dir(config_with("provider/model-a", ""), &invalid);
    let draft = SettingsDraft::from_config(&config);
    assert_eq!(as_strs(draft.model_options()), vec!["provider/model-a"]);
    assert_eq!(as_strs(draft.preset_options()), vec![""]);

    assert!(parse_model_options("[]").is_empty());
    assert!(parse_model_options("not json").is_empty());
    assert!(parse_preset_options("{ broken").is_empty());
    assert!(parse_preset_options("[]").is_empty());
    assert!(load_model_options(&missing).is_empty());
    assert!(load_preset_options(&missing).is_empty());
}

#[test]
fn open_settings_prefills_renders_and_escape_closes_without_applying() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config.clone(), config_file.clone());
    let _ = app.update(Message::OpenSettings);
    assert!(app.settings_open());
    let draft = app.settings().expect("settings draft");
    assert_eq!(draft.language(), Language::En);
    assert_eq!(draft.default_model(), "provider/model-a");
    assert_eq!(draft.default_preset(), "planner-a");
    assert_eq!(draft.error(), None);
    assert_renders(&app);

    let _ = app.update(Message::SettingsModelChanged(
        "provider/model-changed".to_owned(),
    ));
    let _ = app.update(Message::SettingsLanguageChanged(Language::Ru));
    let _ = app.update(escape_event());
    assert!(!app.settings_open());
    assert!(app.settings().is_none());
    assert_eq!(app.config(), &config);
    assert!(!config_file.exists());
    assert_eq!(i18n::language(), Language::En);
}

#[test]
fn settings_save_writes_config_file_and_applies_language() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = with_agent_dir(config_with("alpha/model-a", "planner"), &agent_dir);

    let mut app = App::with_config_file(config, config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsLanguageChanged(Language::Ru));
    let _ = app.update(Message::SettingsModelChanged(" beta/model-c ".to_owned()));
    let _ = app.update(Message::SettingsPresetChanged(" planner-zai ".to_owned()));
    let _ = app.update(Message::SettingsSave);

    assert!(!app.settings_open());
    assert!(app.settings().is_none());
    assert_eq!(app.config().general.language, Language::Ru);
    assert_eq!(app.config().general.default_model, "beta/model-c");
    assert_eq!(app.config().general.default_preset, "planner-zai");
    assert_eq!(i18n::language(), Language::Ru);

    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.language, Language::Ru);
    assert_eq!(loaded.general.default_model, "beta/model-c");
    assert_eq!(loaded.general.default_preset, "planner-zai");
    assert_renders(&app);
}

#[test]
fn settings_pick_list_selection_persists_model_preset_and_empty_preset() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = with_agent_dir(config_with("alpha/model-a", "planner"), &agent_dir);

    let mut app = App::with_config_file(config, config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let draft = app.settings().expect("settings draft");
    assert!(draft
        .model_options()
        .iter()
        .any(|option| option == "override-provider/model-b"));
    assert!(draft
        .preset_options()
        .iter()
        .any(|option| option == "planner-zai"));
    assert_renders(&app);

    let _ = app.update(Message::SettingsModelChanged(
        "override-provider/model-b".to_owned(),
    ));
    let _ = app.update(Message::SettingsPresetChanged("planner-zai".to_owned()));
    let _ = app.update(Message::SettingsSave);
    assert!(!app.settings_open());
    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.default_model, "override-provider/model-b");
    assert_eq!(loaded.general.default_preset, "planner-zai");

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsModelChanged("beta/model-c".to_owned()));
    let _ = app.update(Message::SettingsPresetChanged(String::new()));
    let _ = app.update(Message::SettingsSave);
    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.default_model, "beta/model-c");
    assert_eq!(loaded.general.default_preset, "");
}

#[test]
fn settings_save_rejects_empty_model_and_writes_nothing() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = with_agent_dir(config_with("alpha/model-a", "planner"), &agent_dir);

    let mut app = App::with_config_file(config.clone(), config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsModelChanged("   ".to_owned()));
    let _ = app.update(Message::SettingsPresetChanged("planner-zai".to_owned()));
    let _ = app.update(Message::SettingsLanguageChanged(Language::Ru));
    let _ = app.update(Message::SettingsSave);

    assert!(app.settings_open());
    let draft = app.settings().expect("settings draft remains open");
    assert_eq!(draft.error(), Some(i18n::settings_model_required()));
    assert_eq!(app.config(), &config);
    assert_eq!(i18n::language(), Language::En);
    assert!(!config_file.exists());
    assert_renders(&app);
}

#[test]
fn close_settings_discards_edits() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config.clone(), config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsLanguageChanged(Language::Ru));
    let _ = app.update(Message::SettingsModelChanged(
        "provider/model-other".to_owned(),
    ));
    let _ = app.update(Message::SettingsPresetChanged("other-preset".to_owned()));
    let _ = app.update(Message::CloseSettings);

    assert!(!app.settings_open());
    assert_eq!(app.config(), &config);
    assert_eq!(i18n::language(), Language::En);
    assert!(!config_file.exists());
}

#[test]
fn saved_model_and_preset_are_passed_to_sessions_create() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let agent_dir = write_agent_fixture(project_dir.path());

    let config = with_agent_dir(config_with("alpha/model-a", ""), &agent_dir);
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsModelChanged("beta/model-c".to_owned()));
    let _ = app.update(Message::SettingsPresetChanged("planner".to_owned()));
    let _ = app.update(Message::SettingsSave);
    assert!(!app.settings_open());
    assert_eq!(app.config().general.default_model, "beta/model-c");
    assert_eq!(app.config().general.default_preset, "planner");

    add_project(&mut app, project_dir.path());
    let summary = create_session_and_find(&mut app, &socket_path);
    assert_eq!(summary.model.as_deref(), Some("beta/model-c"));
    assert_eq!(summary.preset.as_deref(), Some("planner"));

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn saved_empty_preset_creates_session_without_preset() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    let (socket_path, handle) = start_daemon(&env);
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let agent_dir = write_agent_fixture(project_dir.path());

    let config = with_agent_dir(config_with("alpha/model-a", "planner"), &agent_dir);
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsPresetChanged(String::new()));
    let _ = app.update(Message::SettingsModelChanged("beta/model-c".to_owned()));
    let _ = app.update(Message::SettingsSave);
    assert_eq!(app.config().general.default_preset, "");
    assert_eq!(app.config().general.default_model, "beta/model-c");

    add_project(&mut app, project_dir.path());
    let summary = create_session_and_find(&mut app, &socket_path);
    assert_eq!(summary.model.as_deref(), Some("beta/model-c"));
    assert_eq!(
        summary.preset, None,
        "empty preset must not be passed to the daemon"
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn settings_draft_preserves_and_applies_theme_preset() {
    let (_serial, _lang) = lock();

    let mut source = Config::default();
    source.general.theme_preset = ThemePreset::Neon;
    source.general.default_model = "provider/model-a".to_owned();
    source.pi.agent_dir = "/nonexistent/hive-settings-test-agent".to_owned();

    let mut draft = SettingsDraft::from_config(&source);
    assert_eq!(draft.theme_preset(), ThemePreset::Neon);

    draft.set_theme_preset(ThemePreset::Calm);
    assert_eq!(draft.theme_preset(), ThemePreset::Calm);
    assert!(draft.validate());
    let mut target = Config::default();
    target.general.theme_preset = ThemePreset::Neon;
    draft.apply(&mut target);
    assert_eq!(target.general.theme_preset, ThemePreset::Calm);

    draft.set_theme_preset(ThemePreset::Neon);
    draft.apply(&mut source);
    assert_eq!(source.general.theme_preset, ThemePreset::Neon);
}

#[test]
fn settings_save_persists_theme_preset_and_applies_theme_immediately() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config, config_file.clone());
    assert_eq!(app.theme().name(), "Orca");

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsThemePresetChanged("neon".to_owned()));
    assert_eq!(
        app.settings().expect("settings draft").theme_preset(),
        ThemePreset::Neon
    );
    assert_eq!(
        app.config().general.theme_preset,
        ThemePreset::Calm,
        "saved config is untouched until Save"
    );
    assert_eq!(
        app.theme().name(),
        "Orca",
        "theme switches only when settings are saved"
    );

    let _ = app.update(Message::SettingsSave);
    assert!(!app.settings_open());
    assert_eq!(app.config().general.theme_preset, ThemePreset::Neon);
    assert_eq!(app.theme().name(), "Orca Neon");
    assert_eq!(app.theme().palette(), hive_ui::theme::NEON_DARK);
    let saved = std::fs::read_to_string(&config_file).expect("saved config readable");
    assert!(
        saved.contains("theme_preset = \"neon\""),
        "saved config = {saved}"
    );
    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.theme_preset, ThemePreset::Neon);
    assert_renders(&app);

    // The theme row uses the searchable select overlay and switching back to Calm persists.
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(
        hive_ui::select::SelectKind::SettingsThemePreset,
    ));
    {
        let select = app.select().expect("theme select open");
        assert_eq!(
            select.kind(),
            hive_ui::select::SelectKind::SettingsThemePreset
        );
        assert_eq!(select.selected(), Some("neon"));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == "calm" && entry.label == i18n::theme_calm()));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == "neon" && entry.label == i18n::theme_orca_neon()));
    }
    let _ = app.update(Message::SelectChosen("calm".to_owned()));
    assert_eq!(
        app.settings().expect("settings draft").theme_preset(),
        ThemePreset::Calm
    );
    let _ = app.update(Message::SettingsSave);
    assert_eq!(app.theme().name(), "Orca");
    let saved = std::fs::read_to_string(&config_file).expect("saved config readable");
    assert!(
        saved.contains("theme_preset = \"calm\""),
        "saved config = {saved}"
    );
}

#[test]
fn settings_view_renders_theme_row_and_current_option_label() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config, config_file);
    let _ = app.update(Message::OpenSettings);
    let texts = rendered_texts(app.view());
    assert!(
        texts
            .iter()
            .any(|text| text == i18n::settings_theme_label()),
        "expected Theme row label in {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == i18n::theme_calm()),
        "expected current Calm option label in {texts:?}"
    );

    let _ = app.update(Message::SettingsThemePresetChanged("neon".to_owned()));
    let texts = rendered_texts(app.view());
    assert!(
        texts.iter().any(|text| text == i18n::theme_orca_neon()),
        "expected current Orca Neon option label in {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == i18n::theme_calm()),
        "calm label must not be shown as the current selection in {texts:?}"
    );
}

#[test]
fn settings_draft_validates_and_applies_concurrent_session_limit() {
    let (_serial, _lang) = lock();

    let mut source = Config::default();
    source.general.default_model = "provider/model-a".to_owned();
    source.pi.agent_dir = "/nonexistent/hive-settings-test-agent".to_owned();

    let mut draft = SettingsDraft::from_config(&source);
    assert_eq!(draft.max_concurrent_sessions(), "3");

    draft.set_max_concurrent_sessions(" 5 ".to_owned());
    assert!(draft.validate());
    assert_eq!(draft.error(), None);
    let mut target = Config::default();
    draft.apply(&mut target);
    assert_eq!(target.general.max_concurrent_sessions, 5);

    for invalid in ["", "0", "abc", "-2", "99999999999"] {
        let mut draft = SettingsDraft::from_config(&source);
        draft.set_max_concurrent_sessions(invalid.to_owned());
        assert!(!draft.validate(), "value {invalid:?} must be rejected");
        assert_eq!(
            draft.error(),
            Some(i18n::settings_concurrency_invalid()),
            "value {invalid:?}"
        );
        let mut target = Config::default();
        target.general.max_concurrent_sessions = 4;
        draft.apply(&mut target);
        assert_eq!(
            target.general.max_concurrent_sessions, 4,
            "invalid value {invalid:?} must leave the config untouched"
        );
    }
}

#[test]
fn settings_save_persists_concurrent_session_limit() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config, config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsConcurrencyChanged("7".to_owned()));
    let _ = app.update(Message::SettingsSave);

    assert!(!app.settings_open());
    assert_eq!(app.config().general.max_concurrent_sessions, 7);
    let saved = std::fs::read_to_string(&config_file).expect("saved config readable");
    assert!(
        saved.contains("max_concurrent_sessions = 7"),
        "saved config = {saved}"
    );
    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.max_concurrent_sessions, 7);
}

#[test]
fn settings_save_rejects_invalid_concurrency_and_writes_nothing() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config.clone(), config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsConcurrencyChanged("0".to_owned()));
    let _ = app.update(Message::SettingsSave);

    assert!(app.settings_open());
    let draft = app.settings().expect("settings draft remains open");
    assert_eq!(draft.error(), Some(i18n::settings_concurrency_invalid()));
    assert_eq!(app.config(), &config);
    assert!(!config_file.exists());
}

#[test]
fn settings_view_renders_concurrency_field_and_hint() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let config_file = dir.path().join("config.toml");
    let config = config_with("provider/model-a", "planner-a");

    let mut app = App::with_config_file(config, config_file);
    let _ = app.update(Message::OpenSettings);
    let texts = rendered_texts(app.view());
    assert!(
        texts
            .iter()
            .any(|text| text == i18n::settings_concurrency_label()),
        "expected Concurrent sessions label in {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "3"),
        "expected current concurrency value in {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text == i18n::settings_concurrency_hint()),
        "expected concurrency hint in {texts:?}"
    );
    let en_hint = i18n::settings_concurrency_hint();
    assert!(
        !en_hint.to_lowercase().contains("restart"),
        "EN hint must not mention a restart: {en_hint:?}"
    );
    i18n::set_language(Language::Ru);
    let ru_hint = i18n::settings_concurrency_hint();
    assert!(
        !ru_hint.to_lowercase().contains("перезапуск"),
        "RU hint must not mention a restart: {ru_hint:?}"
    );
}

fn occupies_slot(state: &str) -> bool {
    matches!(
        state,
        "starting" | "idle" | "running" | "waiting_user" | "compacting"
    )
}

fn wait_for_session_state(
    client: &mut DaemonClient,
    session_id: &str,
    expected: &str,
    deadline: Instant,
) {
    loop {
        let listed = client.sessions_list().expect("sessions.list");
        let state = listed
            .iter()
            .find(|summary| summary.id.as_str() == session_id)
            .map(|summary| summary.state.as_str())
            .unwrap_or_default()
            .to_owned();
        if state == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "session {session_id} stayed in state {state:?}, expected {expected:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn settings_save_applies_concurrency_limit_to_running_daemon_without_restart() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    std::fs::create_dir_all(env.config_dir()).expect("create sandbox config dir");
    std::fs::write(
        env.config_dir().join("config.toml"),
        "[general]\nmax_concurrent_sessions = 1\n",
    )
    .expect("write daemon config.toml");
    let (socket_path, handle) = start_daemon(&env);
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let agent_dir = write_agent_fixture(project_dir.path());

    let mut config = with_agent_dir(config_with("provider/model-a", ""), &agent_dir);
    config.general.max_concurrent_sessions = 1;
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    add_project(&mut app, project_dir.path());
    let first = create_session_and_find(&mut app, &socket_path);

    let before: Vec<String> = app
        .session_tabs()
        .tabs()
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    let _ = app.update(Message::NewSession);
    let second_id = app
        .session_tabs()
        .tabs()
        .iter()
        .find(|tab| !before.contains(&tab.id))
        .expect("second session tab")
        .id
        .clone();

    let mut client = DaemonClient::connect(&socket_path).expect("connect for sessions.list");
    wait_for_session_state(
        &mut client,
        &second_id,
        "queued",
        Instant::now() + Duration::from_secs(5),
    );
    let listed = client.sessions_list().expect("sessions.list");
    let first_state = listed
        .iter()
        .find(|summary| summary.id == first.id)
        .map(|summary| summary.state.as_str())
        .expect("first session in daemon list");
    assert!(
        occupies_slot(first_state),
        "first session must occupy the only slot, got {first_state:?}"
    );

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsConcurrencyChanged("2".to_owned()));
    let _ = app.update(Message::SettingsSave);
    assert!(!app.settings_open());
    assert_eq!(app.config().general.max_concurrent_sessions, 2);

    wait_for_session_state(
        &mut client,
        &second_id,
        "running",
        Instant::now() + Duration::from_secs(8),
    );
    assert!(
        !handle.is_finished(),
        "daemon must stay running without a restart"
    );

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn settings_save_keeps_dialog_open_when_daemon_rejects_concurrency_limit() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let (stub_stop, stub_handle) = spawn_rejecting_stub_daemon(&socket_path);
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let agent_dir = write_agent_fixture(project_dir.path());
    let config = with_agent_dir(config_with("provider/model-a", ""), &agent_dir);
    let old_limit = config.general.max_concurrent_sessions;
    let config_file = env.config_dir().join("config.toml");

    let mut app = App::with_socket(socket_path, config.clone());
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsConcurrencyChanged("9".to_owned()));
    let _ = app.update(Message::SettingsSave);

    assert!(app.settings_open(), "settings dialog must stay open");
    let draft = app.settings().expect("settings draft remains open");
    let expected_prefix = format!("{}: ", i18n::settings_apply_failed());
    assert!(
        draft
            .error()
            .is_some_and(|error| error.starts_with(&expected_prefix)),
        "unexpected settings error: {:?}",
        draft.error()
    );
    assert_eq!(
        app.config().general.max_concurrent_sessions,
        old_limit,
        "failed apply must not update the in-memory limit"
    );
    assert_eq!(app.config(), &config);
    assert!(
        !config_file.exists(),
        "failed apply must not write the config file"
    );

    drop(app);
    stop_stub_daemon(stub_stop, stub_handle);
    drop(env);
}

#[test]
fn settings_save_with_unchanged_concurrency_skips_daemon_apply() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    let socket_path = env.socket_file();
    let (stub_stop, stub_handle) = spawn_rejecting_stub_daemon(&socket_path);
    let project_dir = tempfile::tempdir().expect("project tempdir");
    let agent_dir = write_agent_fixture(project_dir.path());
    let config = with_agent_dir(config_with("provider/model-a", ""), &agent_dir);

    let mut app = App::with_socket(socket_path, config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );

    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::SettingsLanguageChanged(Language::Ru));
    let _ = app.update(Message::SettingsSave);

    assert!(!app.settings_open());
    assert_eq!(app.config().general.language, Language::Ru);

    drop(app);
    stop_stub_daemon(stub_stop, stub_handle);
    drop(env);
}
