use hive_core::config::{General, PipelineMode, UiPolicy};
use hive_core::Config;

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
    assert_eq!(config.general.ui_policy, UiPolicy::Ask);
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
