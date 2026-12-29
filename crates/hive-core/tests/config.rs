use hive_core::config::{
    ExternalModuleConfig, General, Language, PipelineMode, ThemePreset, UiPolicy,
};
use hive_core::Config;
use std::collections::BTreeMap;

#[test]
fn defaults_match_spec_8_3() {
    let config = Config::default();
    assert_eq!(config.general.project_roots, vec!["~/work".to_owned()]);
    assert_eq!(config.general.max_concurrent_sessions, 3);
    assert_eq!(
        config.general.default_model,
        "qwen-token-plan-individual/deepseek-v4.1-flash-1017"
    );
    assert_eq!(config.general.default_thinking, "high");
    assert_eq!(config.general.default_preset, "");
    assert_eq!(config.general.ui_policy, UiPolicy::Ask);
    assert_eq!(config.general.language, Language::En);
    assert_eq!(config.general.theme_preset, ThemePreset::Calm);
    assert_eq!(config.pi.binary, "pi");
    assert!(config.pi.extra_args.is_empty());
    assert!(config.notifications.enabled);
    assert!(config.notifications.only_when_unfocused);
    assert_eq!(
        config.notifications.on,
        vec!["waiting_user", "done", "error"]
    );
    assert_eq!(config.bar.status_file, "~/.local/state/hive/status.json");
    assert_eq!(config.trackers.nexus.cli, "nexus");
    assert!(config.trackers.nexus.enabled);
    assert_eq!(
        config.trackers.nexus.week_filters,
        vec!["week", "overdue", "favorites"]
    );
    assert!(!config.trackers.trello.enabled);
    assert_eq!(config.pipelines.default_mode, PipelineMode::Inside);
    assert_eq!(config.pipelines.max_fix_rounds, 2);
    assert_eq!(config.pipelines.max_parallel_coders, 3);
}

#[test]
fn parses_partial_toml_over_defaults() {
    let config = Config::parse(
        r#"
[general]
max_concurrent_sessions = 5
ui_policy = "auto-trust-safe"

[pipelines]
default_mode = "hive"
"#,
    )
    .expect("config parses");

    assert_eq!(config.general.max_concurrent_sessions, 5);
    assert_eq!(config.general.ui_policy, UiPolicy::AutoTrustSafe);
    assert_eq!(config.pipelines.default_mode, PipelineMode::Hive);
    // untouched fields keep their defaults
    assert_eq!(
        config.general.default_model,
        General::default().default_model
    );
    assert_eq!(config.pipelines.max_fix_rounds, 2);
    assert!(config.notifications.enabled);
}

#[test]
fn rejects_secret_key_with_value() {
    let err = Config::parse(
        r#"
[general]
project_roots = ["~/work"]
api_token = "sk-live-should-not-be-here"
"#,
    )
    .expect_err("secret key must be rejected");

    let message = err.to_string();
    assert!(message.contains("api_token"), "message = {message}");
}

#[test]
fn rejects_nested_secret_key_with_value() {
    let err = Config::parse(
        r#"
[pi]
password = "hunter2"
"#,
    )
    .expect_err("nested secret key must be rejected");
    assert!(err.to_string().contains("password"));
}

#[test]
fn allows_secret_key_with_empty_value() {
    // The validator rejects keys that carry a value; an empty placeholder is allowed.
    let config = Config::parse(
        r#"
[general]
token = ""
"#,
    )
    .expect("empty secret value is allowed");
    assert_eq!(config.general.max_concurrent_sessions, 3);
}

#[test]
fn module_defaults_match_spec_8_3() {
    let config = Config::default();
    assert_eq!(config.modules.enabled, vec!["demo".to_owned()]);
    assert_eq!(config.modules.demo.items_per_refresh, 20);
}

#[test]
fn parses_modules_section() {
    let config = Config::parse(
        r#"
[modules]
enabled = ["demo"]

[modules.demo]
items_per_refresh = 20
"#,
    )
    .expect("modules config parses");
    assert_eq!(config.modules.enabled, vec!["demo".to_owned()]);
    assert_eq!(config.modules.demo.items_per_refresh, 20);

    // Partial module configs keep module defaults.
    let partial = Config::parse(
        r#"
[modules]
enabled = ["demo", "other"]
"#,
    )
    .expect("partial modules config parses");
    assert_eq!(
        partial.modules.enabled,
        vec!["demo".to_owned(), "other".to_owned()]
    );
    assert_eq!(partial.modules.demo.items_per_refresh, 20);
}

#[test]
fn rejects_secret_key_inside_modules_table() {
    let err = Config::parse(
        r#"
[modules.demo]
api_key = "x"
"#,
    )
    .expect_err("secret key in module section must be rejected");
    assert!(err.to_string().contains("api_key"));
}

#[test]
fn toml_errors_redact_values_and_report_position() {
    let broken =
        Config::parse("[pi]\ntoken = \"super-secret-value\n").expect_err("broken TOML must fail");
    let broken_message = broken.to_string();
    assert!(
        !broken_message.contains("super-secret-value"),
        "message = {broken_message}"
    );
    assert!(
        broken_message.contains("line 2"),
        "message = {broken_message}"
    );

    let wrong_type = Config::parse("[general]\nmax_concurrent_sessions = \"secret-value-123\"\n")
        .expect_err("wrong type must fail");
    let wrong_type_message = wrong_type.to_string();
    assert!(
        !wrong_type_message.contains("secret-value-123"),
        "message = {wrong_type_message}"
    );
    assert!(
        wrong_type_message.contains("line 2"),
        "message = {wrong_type_message}"
    );
    assert!(
        wrong_type_message.contains("expected u32"),
        "message = {wrong_type_message}"
    );
}

#[test]
fn parses_default_preset_and_defaults_to_empty() {
    assert_eq!(Config::default().general.default_preset, "");
    let config = Config::parse(
        r#"
[general]
default_preset = "planner"
default_model = "prov/model"
default_thinking = "low"
"#,
    )
    .expect("config with default_preset parses");
    assert_eq!(config.general.default_preset, "planner");
    assert_eq!(config.general.default_model, "prov/model");
    assert_eq!(config.general.default_thinking, "low");
}

#[test]
fn parses_language() {
    let config = Config::parse(
        r#"
[general]
language = "ru"
"#,
    )
    .expect("language config parses");
    assert_eq!(config.general.language, Language::Ru);

    let english = Config::parse(
        r#"
[general]
language = "en"
"#,
    )
    .expect("english language config parses");
    assert_eq!(english.general.language, Language::En);
}

#[test]
fn parses_theme_preset_and_defaults_to_calm() {
    assert_eq!(Config::default().general.theme_preset, ThemePreset::Calm);

    let partial = Config::parse(
        r#"
[general]
max_concurrent_sessions = 4
"#,
    )
    .expect("partial config without theme_preset parses");
    assert_eq!(partial.general.theme_preset, ThemePreset::Calm);

    let neon = Config::parse(
        r#"
[general]
theme_preset = "neon"
"#,
    )
    .expect("neon theme_preset parses");
    assert_eq!(neon.general.theme_preset, ThemePreset::Neon);

    let calm = Config::parse(
        r#"
[general]
theme_preset = "calm"
"#,
    )
    .expect("calm theme_preset parses");
    assert_eq!(calm.general.theme_preset, ThemePreset::Calm);
}

#[test]
fn theme_preset_save_round_trips_calm_and_neon() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    for (preset, expected) in [
        (ThemePreset::Calm, "theme_preset = \"calm\""),
        (ThemePreset::Neon, "theme_preset = \"neon\""),
    ] {
        let mut config = Config::default();
        config.general.theme_preset = preset;
        config.save(&path).expect("config saves");
        let saved = std::fs::read_to_string(&path).expect("saved config readable");
        assert!(saved.contains(expected), "saved config = {saved}");
        let loaded = Config::load(&path).expect("saved config loads");
        assert_eq!(loaded.general.theme_preset, preset);
        assert_eq!(loaded, config);
    }
}

#[test]
fn rejects_invalid_theme_preset() {
    let err = Config::parse(
        r#"
[general]
theme_preset = "cyber"
"#,
    )
    .expect_err("unknown theme_preset must fail");
    assert!(err.to_string().contains("invalid config TOML"));
}

#[test]
fn rejects_invalid_language() {
    let err = Config::parse(
        r#"
[general]
language = "de"
"#,
    )
    .expect_err("unknown language must fail");
    assert!(err.to_string().contains("invalid config TOML"));
}

#[test]
fn save_creates_parent_directories_and_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("config.toml");
    let mut config = Config::default();
    config.general.language = Language::Ru;
    config.general.default_model = "provider/model-ru".to_owned();
    config.general.default_preset = "planner".to_owned();
    config.general.max_concurrent_sessions = 7;
    config.pipelines.default_mode = PipelineMode::Hive;

    config.save(&path).expect("config saves");
    assert!(path.exists(), "save must create missing parent directories");
    let saved = std::fs::read_to_string(&path).expect("saved config readable");
    assert!(
        saved.contains("language = \"ru\""),
        "saved config = {saved}"
    );
    assert!(
        saved.contains("default_preset = \"planner\""),
        "saved config = {saved}"
    );
    let leftovers = std::fs::read_dir(path.parent().expect("parent"))
        .expect("read parent")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name())
        .collect::<Vec<_>>();
    assert_eq!(
        leftovers.len(),
        1,
        "temporary file must be gone: {leftovers:?}"
    );

    let loaded = Config::load(&path).expect("saved config loads");
    assert_eq!(loaded.general.language, Language::Ru);
    assert_eq!(loaded.general.default_model, "provider/model-ru");
    assert_eq!(loaded.general.default_preset, "planner");
    assert_eq!(loaded, config);
}

#[test]
fn save_overwrites_existing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    let mut first = Config::default();
    first.general.language = Language::Ru;
    first.save(&path).expect("first save");
    let mut second = Config::default();
    second.general.language = Language::En;
    second.general.default_preset = "planner".to_owned();
    second.save(&path).expect("second save");
    let loaded = Config::load(&path).expect("config loads");
    assert_eq!(loaded.general.language, Language::En);
    assert_eq!(loaded.general.default_preset, "planner");
}

#[test]
fn external_modules_default_to_empty() {
    let config = Config::default();
    assert!(config.modules.external.is_empty());

    let parsed = Config::parse("\n[modules]\nenabled = [\"demo\"]\n").expect("config parses");
    assert!(parsed.modules.external.is_empty());
}

#[test]
fn parses_external_modules_section() {
    let config = Config::parse(
        r#"
[modules]
enabled = ["demo", "echo"]

[modules.external.echo]
command = "/bin/echo"
args = ["--mode", "normal"]
env = ["A=B"]
"#,
    )
    .expect("external modules config parses");
    assert_eq!(
        config.modules.enabled,
        vec!["demo".to_owned(), "echo".to_owned()]
    );
    let mut expected = BTreeMap::new();
    expected.insert(
        "echo".to_owned(),
        ExternalModuleConfig {
            command: "/bin/echo".to_owned(),
            args: vec!["--mode".to_owned(), "normal".to_owned()],
            env: vec!["A=B".to_owned()],
        },
    );
    assert_eq!(config.modules.external, expected);

    // Omitted args/env keep their empty defaults.
    let minimal = Config::parse(
        r#"
[modules.external.echo]
command = "/bin/echo"
"#,
    )
    .expect("minimal external module config parses");
    assert_eq!(
        minimal.modules.external["echo"],
        ExternalModuleConfig {
            command: "/bin/echo".to_owned(),
            ..ExternalModuleConfig::default()
        }
    );
}

#[test]
fn rejects_secret_key_inside_external_module_section() {
    let err = Config::parse(
        r#"
[modules.external.echo]
command = "/bin/echo"
token = "x"
"#,
    )
    .expect_err("secret key in external module section must be rejected");
    assert!(err.to_string().contains("token"), "err = {err}");
}

#[test]
fn rejects_malformed_external_module_env_entries() {
    let missing_equals = Config::parse(
        r#"
[modules.external.echo]
command = "/bin/echo"
env = ["SECRET_WITHOUT_EQUALS"]
"#,
    )
    .expect_err("env entry without `=` must be rejected");
    let message = missing_equals.to_string();
    assert!(message.contains("invalid env entry"), "message = {message}");
    assert!(message.contains("KEY=VALUE"), "message = {message}");
    assert!(
        !message.contains("SECRET_WITHOUT_EQUALS"),
        "error must not echo the malformed entry: {message}"
    );

    let empty_key = Config::parse(
        r#"
[modules.external.echo]
command = "/bin/echo"
env = ["=super-secret-value"]
"#,
    )
    .expect_err("env entry with empty key must be rejected");
    let message = empty_key.to_string();
    assert!(
        message.contains("key must not be empty"),
        "message = {message}"
    );
    assert!(
        !message.contains("super-secret-value"),
        "error must not echo the value: {message}"
    );
}

#[test]
fn rejects_secret_keys_in_external_module_env() {
    for (entry, key) in [
        ("API_TOKEN=super-secret-value", "API_TOKEN"),
        ("db_password=hunter2", "db_password"),
        ("SERVICE_SECRET=top-secret", "SERVICE_SECRET"),
        ("ssh_key=private-material", "ssh_key"),
    ] {
        let err = Config::parse(&format!(
            "[modules.external.echo]\ncommand = \"/bin/echo\"\nenv = [{entry:?}]\n"
        ))
        .expect_err("secret-like env key must be rejected");
        let message = err.to_string();
        assert!(message.contains(key), "message = {message}");
        assert!(
            !message.contains("super-secret-value")
                && !message.contains("hunter2")
                && !message.contains("top-secret")
                && !message.contains("private-material"),
            "error must not echo the value: {message}"
        );
    }

    // Non-secret env entries (including values containing `=`) still parse.
    let config = Config::parse(
        r#"
[modules.external.echo]
command = "/bin/echo"
env = ["A=B", "OPTS=a=b", "FAKE_MODULE_MODE=normal"]
"#,
    )
    .expect("harmless env entries parse");
    assert_eq!(
        config.modules.external["echo"].env,
        vec!["A=B", "OPTS=a=b", "FAKE_MODULE_MODE=normal"]
    );
}
