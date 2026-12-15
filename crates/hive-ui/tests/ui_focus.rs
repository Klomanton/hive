//! T13 GUI focus reporting: `state_dir/focus.json` reflects window focus and the active tab.

use std::fs;
use std::path::Path;

use hive_core::Config;
use hive_testkit::SandboxEnv;
use hive_ui::app::{App, Message};
use serde_json::{json, Value};

fn read_focus(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("focus.json exists");
    let value: Value = serde_json::from_str(&text).expect("valid focus.json");
    let object = value.as_object().expect("focus.json is an object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["focused", "session"], "exact focus.json keys");
    value
}

fn assert_focus(path: &Path, focused: bool, session: Option<&str>) {
    let value = read_focus(path);
    assert_eq!(value["focused"], json!(focused));
    assert_eq!(
        value["session"],
        match session {
            Some(id) => json!(id),
            None => Value::Null,
        }
    );
}

fn config_without_projects() -> Config {
    let mut config = Config::default();
    config.general.project_roots = Vec::new();
    config
}

#[test]
fn with_socket_reports_window_focus_and_active_session() {
    let env = SandboxEnv::new();
    let focus_path = env.state_dir().join("focus.json");
    let mut app = App::with_socket(env.socket_file(), config_without_projects());

    let _ = app.update(Message::WindowFocusChanged(true));
    assert_focus(&focus_path, true, None);

    let _ = app.update(Message::NewSession);
    assert_focus(&focus_path, true, Some("session-1"));

    let _ = app.update(Message::NewSession);
    assert_focus(&focus_path, true, Some("session-2"));

    let _ = app.update(Message::ActivateTab("session-1".to_owned()));
    assert_focus(&focus_path, true, Some("session-1"));

    let _ = app.update(Message::RequestCloseTab("session-1".to_owned()));
    assert_focus(&focus_path, true, Some("session-2"));

    let _ = app.update(Message::WindowFocusChanged(false));
    assert_focus(&focus_path, false, Some("session-2"));

    let _ = app.update(Message::RequestCloseTab("session-2".to_owned()));
    assert_focus(&focus_path, false, None);

    let entries: Vec<String> = fs::read_dir(env.state_dir())
        .expect("read sandbox state dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(entries, vec!["focus.json".to_owned()], "no temp leftovers");
}

#[test]
fn app_new_writes_focus_to_env_state_dir() {
    let env = SandboxEnv::new();
    fs::write(
        env.config_dir().join("config.toml"),
        "[general]\nproject_roots = []\n",
    )
    .expect("write sandbox config");
    let focus_path = env.state_dir().join("focus.json");

    let mut app = App::new();
    let _ = app.update(Message::WindowFocusChanged(true));
    let _ = app.update(Message::NewSession);
    assert_focus(&focus_path, true, Some("session-1"));
}

#[test]
fn local_app_never_writes_focus_file() {
    let env = SandboxEnv::new();
    let focus_path = env.state_dir().join("focus.json");
    let mut app = App::local(config_without_projects());

    let _ = app.update(Message::WindowFocusChanged(true));
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::NewSession);
    let _ = app.update(Message::ActivateTab("session-1".to_owned()));
    let _ = app.update(Message::RequestCloseTab("session-1".to_owned()));
    let _ = app.update(Message::WindowFocusChanged(false));

    assert!(!focus_path.exists(), "local app must not write focus.json");
    assert_eq!(
        fs::read_dir(env.state_dir())
            .expect("read sandbox state dir")
            .count(),
        0,
        "local app must not write anything into the state dir"
    );
}
