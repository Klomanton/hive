//! Searchable select component and dropdown flow tests (spec §12).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hive_core::{Config, Language, SessionState};
use hive_daemon::DaemonError;
use hive_testkit::{console_binary_path, SandboxEnv};
use hive_ui::app::{App, AppPage, Message};
use hive_ui::client::DaemonClient;
use hive_ui::i18n;
use hive_ui::select::{SearchSelect, SelectKind, SelectOption};
use iced::advanced::widget::Tree;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event as KeyEvent, Key, Location, Modifiers};

/// Serializes app-level tests because the interface language is process-wide state.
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

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn assert_renders(app: &App) {
    let element = app.view();
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0, "view must render headlessly");
}

fn escape_event() -> Message {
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

fn option(value: &str, label: &str) -> SelectOption {
    SelectOption {
        value: value.to_owned(),
        label: label.to_owned(),
    }
}

fn sample_select() -> SearchSelect {
    SearchSelect::new(
        SelectKind::HistoryState,
        "Title",
        "Search…",
        vec![
            option("alpha", "Alpha Model"),
            option("beta", "Бета Модель"),
            option("gamma-model", "Gamma"),
        ],
        Some("beta".to_owned()),
        "Ничего не найдено",
    )
}

#[test]
fn search_select_filters_case_insensitively_by_label_and_value() {
    let mut select = sample_select();
    assert_eq!(select.kind(), SelectKind::HistoryState);
    assert_eq!(select.title(), "Title");
    assert_eq!(select.placeholder(), "Search…");
    assert_eq!(select.options().len(), 3);
    assert_eq!(select.selected(), Some("beta"));
    assert_eq!(select.empty_text(), "Ничего не найдено");

    let all: Vec<&str> = select
        .filtered()
        .iter()
        .map(|entry| entry.value.as_str())
        .collect();
    assert_eq!(all, vec!["alpha", "beta", "gamma-model"]);
    assert_eq!(select.first_filtered_value(), Some("alpha"));
    assert_eq!(
        select.enter_value(),
        Some("beta"),
        "blank query confirms the currently selected value"
    );

    select.set_query("ALPHA".to_owned());
    let matched: Vec<&str> = select
        .filtered()
        .iter()
        .map(|entry| entry.value.as_str())
        .collect();
    assert_eq!(matched, vec!["alpha"], "label match is case-insensitive");
    assert_eq!(select.first_filtered_value(), Some("alpha"));
    assert_eq!(select.enter_value(), Some("alpha"));

    select.set_query("gamma-model".to_owned());
    let matched: Vec<&str> = select
        .filtered()
        .iter()
        .map(|entry| entry.value.as_str())
        .collect();
    assert_eq!(matched, vec!["gamma-model"], "value substring matches");

    select.set_query("модель".to_owned());
    let matched: Vec<&str> = select
        .filtered()
        .iter()
        .map(|entry| entry.value.as_str())
        .collect();
    assert_eq!(matched, vec!["beta"], "localized label substring matches");

    select.set_query("none-such".to_owned());
    assert!(select.filtered().is_empty());
    assert_eq!(select.first_filtered_value(), None);

    select.set_query("   ".to_owned());
    assert_eq!(
        select.filtered().len(),
        3,
        "blank query returns all options"
    );
    assert_eq!(select.first_filtered_value(), Some("alpha"));
    assert_eq!(select.enter_value(), Some("beta"));

    let unselected = SearchSelect::new(
        SelectKind::SettingsModel,
        "Model",
        "Search…",
        vec![option("alpha", "Alpha"), option("beta", "Beta")],
        None,
        "No matches",
    );
    assert_eq!(unselected.enter_value(), None);
}

fn config_with_fixture(agent_dir: &Path) -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config.general.language = Language::En;
    config.general.default_model = "provider-a/model-one".to_owned();
    config.general.default_preset = "planner".to_owned();
    config.pi.agent_dir = agent_dir.to_string_lossy().into_owned();
    config
}

fn write_agent_fixture(dir: &Path) -> PathBuf {
    let agent_dir = dir.join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent fixture dir");
    fs::write(
        agent_dir.join("models-store.json"),
        r#"{
          "provider-a": {"models": [{"id": "model-one"}]},
          "provider-b": {"models": [{"id": "model-two"}]}
        }"#,
    )
    .expect("write models-store.json");
    fs::write(
        agent_dir.join("presets.json"),
        r#"{
          "planner": {"provider": "provider-a", "model": "model-one"},
          "planner-zai": {"provider": "provider-b", "model": "model-two"}
        }"#,
    )
    .expect("write presets.json");
    agent_dir
}

#[test]
fn settings_searchable_selects_apply_and_persist() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = config_with_fixture(&agent_dir);

    let mut app = App::with_config_file(config, config_file.clone());
    let _ = app.update(Message::OpenSettings);

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsModel));
    let select = app.select().expect("model select open");
    assert_eq!(select.kind(), SelectKind::SettingsModel);
    assert_eq!(select.title(), i18n::settings_model_label());
    assert_eq!(select.selected(), Some("provider-a/model-one"));
    assert!(select
        .options()
        .iter()
        .any(|entry| entry.value == "provider-b/model-two"));

    let _ = app.update(Message::SelectQueryChanged("two".to_owned()));
    let select = app.select().expect("model select still open");
    assert_eq!(select.filtered().len(), 1);
    assert_eq!(select.filtered()[0].value, "provider-b/model-two");
    assert!(
        select.filtered()[0].label.contains("provider-b/model-two"),
        "option label should display the model"
    );
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none());
    assert_eq!(
        app.settings().expect("settings draft").default_model(),
        "provider-b/model-two"
    );

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsPreset));
    {
        let select = app.select().expect("preset select open");
        assert_eq!(select.kind(), SelectKind::SettingsPreset);
        assert_eq!(select.selected(), Some("planner"));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value.is_empty() && entry.label == i18n::settings_preset_none()));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == "planner-zai"));
    }
    let _ = app.update(Message::SelectChosen("planner-zai".to_owned()));
    assert!(app.select().is_none());
    assert_eq!(
        app.settings().expect("settings draft").default_preset(),
        "planner-zai"
    );

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsLanguage));
    {
        let select = app.select().expect("language select open");
        assert_eq!(select.selected(), Some("en"));
        assert_eq!(select.options().len(), 2);
    }
    let _ = app.update(Message::SelectChosen("ru".to_owned()));
    assert_eq!(
        app.settings().expect("settings draft").language(),
        Language::Ru,
        "draft language switches immediately"
    );
    assert_eq!(
        app.config().general.language,
        Language::En,
        "saved config language is untouched until Save"
    );
    assert_eq!(
        i18n::language(),
        Language::En,
        "global UI language switches only when saved"
    );

    let _ = app.update(Message::SettingsSave);
    assert!(!app.settings_open());
    let loaded = Config::load(&config_file).expect("load saved config");
    assert_eq!(loaded.general.language, Language::Ru);
    assert_eq!(loaded.general.default_model, "provider-b/model-two");
    assert_eq!(loaded.general.default_preset, "planner-zai");
    assert_eq!(i18n::language(), Language::Ru);
    assert_renders(&app);
}

#[test]
fn settings_select_close_and_escape_only_close_topmost_overlay() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = config_with_fixture(&agent_dir);

    let mut app = App::with_config_file(config.clone(), config_file.clone());
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsModel));
    assert!(app.select().is_some());
    let _ = app.update(Message::CloseSelect);
    assert!(app.select().is_none());
    assert!(app.settings_open(), "Cancel keeps the settings modal open");

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsLanguage));
    assert!(app.select().is_some());
    let _ = app.update(escape_event());
    assert!(app.select().is_none(), "Esc closes the searchable select");
    assert!(
        app.settings_open(),
        "Esc in a select must leave the settings modal open"
    );

    let _ = app.update(escape_event());
    assert!(!app.settings_open(), "second Esc closes settings");
    assert_eq!(app.config(), &config);
    assert!(!config_file.exists());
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

fn wait_for_state(client: &mut DaemonClient, id: &str, expected: SessionState) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let sessions = client.sessions_list().expect("sessions.list");
        if sessions
            .iter()
            .any(|summary| summary.id.as_str() == id && summary.state == expected)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "session `{id}` did not reach {expected:?}: {sessions:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn history_searchable_selects_filter_projects_and_states() {
    let (_serial, _lang) = lock();
    let env = SandboxEnv::new();
    let project_a = tempfile::Builder::new()
        .prefix("select-project-a")
        .tempdir()
        .expect("project a tempdir");
    let project_b = tempfile::Builder::new()
        .prefix("select-project-b")
        .tempdir()
        .expect("project b tempdir");
    let (socket_path, handle) = start_daemon(&env);

    let running_id = {
        let mut client = DaemonClient::connect(&socket_path).expect("connect fixture client");
        client
            .projects_add(project_a.path())
            .expect("projects.add a");
        client
            .projects_add(project_b.path())
            .expect("projects.add b");
        let running = client
            .sessions_create(
                project_a.path(),
                Some("Running session"),
                None,
                Some("fake/model"),
                None,
                None,
            )
            .expect("create running session");
        let stopped = client
            .sessions_create(
                project_b.path(),
                Some("Stopped session"),
                None,
                Some("fake/model"),
                None,
                None,
            )
            .expect("create stopped session");
        wait_for_state(&mut client, running.id.as_str(), SessionState::Running);
        wait_for_state(&mut client, stopped.id.as_str(), SessionState::Running);
        client
            .request(
                "sessions.abort",
                serde_json::json!({"session_id": stopped.id.as_str()}),
            )
            .expect("sessions.abort");
        wait_for_state(&mut client, stopped.id.as_str(), SessionState::Stopped);
        running.id.as_str().to_owned()
    };

    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    let mut app = App::with_socket(socket_path.clone(), config);
    assert!(
        app.status().is_none(),
        "unexpected status: {:?}",
        app.status()
    );
    let _ = app.update(Message::OpenHistory);
    assert_eq!(app.page(), AppPage::History);
    assert!(
        app.history()
            .sessions()
            .iter()
            .any(|summary| summary.id.as_str() == running_id),
        "history must load the created session: {:?}",
        app.history().sessions()
    );

    let project_a_text = project_a.path().to_string_lossy().into_owned();
    let project_b_text = project_b.path().to_string_lossy().into_owned();

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    {
        let select = app.select().expect("project select open");
        assert_eq!(select.kind(), SelectKind::HistoryProject);
        assert_eq!(select.title(), i18n::history_project_filter_title());
        assert_eq!(select.selected(), Some(""));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value.is_empty() && entry.label == i18n::history_all_projects()));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == project_a_text));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == project_b_text));

        let _ = app.update(Message::SelectQueryChanged("select-project-a".to_owned()));
        let select = app.select().expect("project select still open");
        assert_eq!(select.filtered().len(), 1);
        assert_eq!(select.filtered()[0].value, project_a_text);
    }
    let _ = app.update(Message::SelectChosen(project_a_text.clone()));
    assert!(app.select().is_none());
    assert_eq!(
        app.history().project_filter(),
        Some(project_a_text.as_str())
    );
    assert!(!app.history().entries().is_empty());
    assert!(app
        .history()
        .entries()
        .iter()
        .all(|entry| entry.project_path == project_a.path()));

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    let _ = app.update(Message::SelectQueryChanged("no-such-project".to_owned()));
    let _ = app.update(Message::SelectFirstMatch);
    assert!(
        app.select().is_some(),
        "Enter on an empty filtered list keeps the select open"
    );
    let _ = app.update(Message::CloseSelect);

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    {
        let select = app.select().expect("state select open");
        assert_eq!(select.kind(), SelectKind::HistoryState);
        assert_eq!(select.title(), i18n::history_state_filter_title());
        assert_eq!(select.selected(), Some(""));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value.is_empty() && entry.label == i18n::history_all_states()));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == "running"));
        assert!(select
            .options()
            .iter()
            .any(|entry| entry.value == "stopped"));
    }
    let _ = app.update(Message::SelectQueryChanged("run".to_owned()));
    {
        let select = app.select().expect("state select still open");
        assert_eq!(select.filtered().len(), 1);
        assert_eq!(select.first_filtered_value(), Some("running"));
    }
    let _ = app.update(Message::SelectFirstMatch);
    assert_eq!(app.history().state_filter(), Some(SessionState::Running));
    assert!(!app.history().entries().is_empty());
    assert!(app
        .history()
        .entries()
        .iter()
        .all(|entry| entry.state == SessionState::Running));

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    let _ = app.update(Message::SelectChosen(String::new()));
    assert_eq!(app.history().project_filter(), None);

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    let _ = app.update(Message::SelectChosen("stopped".to_owned()));
    assert_eq!(app.history().state_filter(), Some(SessionState::Stopped));
    assert!(!app.history().entries().is_empty());
    assert!(app
        .history()
        .entries()
        .iter()
        .all(|entry| entry.state == SessionState::Stopped));

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryState));
    let _ = app.update(Message::SelectChosen(String::new()));
    assert_eq!(app.history().state_filter(), None);

    let _ = app.update(Message::OpenSelect(SelectKind::HistoryProject));
    assert_renders(&app);
    let _ = app.update(Message::CloseSelect);

    drop(app);
    shutdown_daemon(&socket_path, handle);
    drop(env);
}

#[test]
fn empty_query_enter_keeps_current_selection() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let mut config = config_with_fixture(&agent_dir);
    config.general.default_preset = "planner-zai".to_owned();
    config.general.default_model = "provider-a/model-one".to_owned();

    let mut app = App::with_config_file(config, config_file);
    let _ = app.update(Message::OpenSettings);

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsPreset));
    assert_eq!(
        app.select().and_then(SearchSelect::selected),
        Some("planner-zai")
    );
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none(), "Enter closes the select");
    assert_eq!(
        app.settings().expect("settings draft").default_preset(),
        "planner-zai",
        "empty-query Enter must not jump to the empty No preset option"
    );

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsModel));
    assert_eq!(
        app.select().and_then(SearchSelect::selected),
        Some("provider-a/model-one")
    );
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none(), "Enter closes the model select");
    assert_eq!(
        app.settings().expect("settings draft").default_model(),
        "provider-a/model-one",
        "empty-query Enter keeps the configured model"
    );

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsModel));
    let _ = app.update(Message::SelectQueryChanged("provider-b".to_owned()));
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none());
    assert_eq!(
        app.settings().expect("settings draft").default_model(),
        "provider-b/model-two",
        "non-empty query Enter picks the first filtered match"
    );

    let _ = app.update(Message::OpenSelect(SelectKind::SettingsPreset));
    let _ = app.update(Message::SelectQueryChanged("   ".to_owned()));
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none());
    assert_eq!(
        app.settings().expect("settings draft").default_preset(),
        "planner-zai",
        "whitespace-only query Enter keeps the current preset"
    );
}

#[test]
fn empty_default_preset_enter_keeps_empty_preset() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let mut config = config_with_fixture(&agent_dir);
    config.general.default_preset = String::new();

    let mut app = App::with_config_file(config, config_file);
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsPreset));
    assert_eq!(app.select().and_then(SearchSelect::selected), Some(""));
    let _ = app.update(Message::SelectFirstMatch);
    assert!(app.select().is_none());
    assert_eq!(app.settings().expect("settings draft").default_preset(), "");
}

#[test]
fn open_select_renders_headlessly_with_search_input_id() {
    let (_serial, _lang) = lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let agent_dir = write_agent_fixture(dir.path());
    let config_file = dir.path().join("config.toml");
    let config = config_with_fixture(&agent_dir);

    let mut app = App::with_config_file(config, config_file);
    let _ = app.update(Message::OpenSettings);
    let _ = app.update(Message::OpenSelect(SelectKind::SettingsPreset));
    assert!(app.select().is_some());
    assert_eq!(
        hive_ui::views::select::search_input_id(),
        iced::widget::Id::new(hive_ui::views::select::SEARCH_INPUT_ID)
    );
    assert_renders(&app);
}
