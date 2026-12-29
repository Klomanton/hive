use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_core::config::ExternalModuleConfig;
use hive_daemon::modules::external::ExternalModule;
use hive_daemon::modules::host::{ModuleHost, DEFAULT_TIMEOUT};
use hive_mod_api::{Filter, Health, Item, ModuleError, Registry};
use hive_testkit::module_binary_path;
use serde_json::json;
use tempfile::TempDir;

fn module_config(id: &str, envs: &[(&str, &str)]) -> ExternalModuleConfig {
    let binary = module_binary_path().expect("fake-module binary");
    let mut env = vec![
        format!("FAKE_MODULE_ID={id}"),
        "FAKE_MODULE_MODE=normal".to_owned(),
    ];
    env.extend(envs.iter().map(|(key, value)| format!("{key}={value}")));
    ExternalModuleConfig {
        command: binary.to_string_lossy().into_owned(),
        args: Vec::new(),
        env,
    }
}

fn host_with(id: &str, envs: &[(&str, &str)]) -> ModuleHost {
    let mut registry = Registry::new();
    registry
        .register(Arc::new(ExternalModule::new(id, module_config(id, envs))))
        .expect("register external module");
    ModuleHost::new(Arc::new(registry))
}

fn call_log_lines(path: &std::path::Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn external_module_full_flow_and_call_log() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with("echo", &[("FAKE_MODULE_CALL_LOG", &log_value)]);

    let modules = host.list();
    assert_eq!(modules.len(), 1);
    let info = &modules[0];
    assert_eq!(info.id, "echo");
    assert_eq!(info.health, Health::Ready);
    // The health probe handshakes before list() reads version/display name.
    assert_eq!(info.version, "1.2.3");
    assert_eq!(info.display_name, "Echo");

    let fetched = host
        .call_fetch(
            "echo",
            &Filter {
                query: Some("three".to_owned()),
                group: None,
            },
            DEFAULT_TIMEOUT,
        )
        .expect("fetch");
    assert_eq!(fetched.items.len(), 1);
    assert_eq!(fetched.items[0].id, "e-3");

    let detail = host
        .call_describe("echo", "e-1", DEFAULT_TIMEOUT)
        .expect("describe");
    assert_eq!(detail.item.id, "e-1");
    assert_eq!(detail.description, "Echo item e-1");
    assert_eq!(detail.actions.len(), 2);

    let item = Item {
        id: "e-1".to_owned(),
        title: "Echo one".to_owned(),
        ..Item::default()
    };
    let actions = host
        .call_actions("echo", &item, DEFAULT_TIMEOUT)
        .expect("actions");
    let ids: Vec<&str> = actions.iter().map(|spec| spec.id.as_str()).collect();
    assert_eq!(ids, vec!["comment", "status.review"]);

    let preview = json!({"text": "hello"});
    let dry_run = host
        .call_perform("echo", "comment", &preview, true, DEFAULT_TIMEOUT)
        .expect("dry-run perform");
    assert!(dry_run.dry_run);
    assert_eq!(dry_run.message, "dry-run comment");
    assert_eq!(dry_run.payload_preview, Some(preview));

    let performed = host
        .call_perform("echo", "status.review", &json!({}), false, DEFAULT_TIMEOUT)
        .expect("perform");
    assert!(!performed.dry_run);
    assert_eq!(performed.message, "done status.review");

    let config: toml::Value =
        toml::from_str("[modules.echo]\nsetting = \"x\"\n").expect("toml value");
    host.call_configure("echo", &config, DEFAULT_TIMEOUT)
        .expect("configure");

    let modules = host.list();
    assert_eq!(modules[0].version, "1.2.3");
    assert_eq!(modules[0].display_name, "Echo");
    assert_eq!(modules[0].health, Health::Ready);

    let lines = call_log_lines(&log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "hello").count(),
        1,
        "one process should handshake once: {lines:?}"
    );
    for method in ["health", "fetch", "describe", "execute", "configure"] {
        assert!(
            lines.iter().any(|line| line == method),
            "missing `{method}` in call log: {lines:?}"
        );
    }
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.as_str() == "execute")
            .count(),
        2
    );
    assert!(
        lines
            .iter()
            .filter(|line| line.as_str() == "describe")
            .count()
            >= 2,
        "describe should be called directly and via actions: {lines:?}"
    );
}

#[test]
fn incompatible_api_version_fails_handshake_and_all_calls() {
    let host = host_with("echo", &[("FAKE_MODULE_MODE", "bad-api-version")]);

    let modules = host.list();
    assert_eq!(modules.len(), 1);
    match &modules[0].health {
        Health::Unavailable(reason) => {
            assert!(
                reason.contains("incompatible api_version"),
                "unexpected health reason: {reason}"
            );
            assert!(reason.contains("99") && reason.contains('1'), "{reason}");
        }
        other => panic!("expected unavailable health, got {other:?}"),
    }

    let err = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("fetch must fail after bad handshake");
    match err {
        ModuleError::Unavailable(reason) => {
            assert!(
                reason.contains("incompatible api_version"),
                "unexpected error: {reason}"
            );
            assert!(reason.contains("99") && reason.contains('1'), "{reason}");
        }
        other => panic!("expected unavailable error, got {other:?}"),
    }
}

#[test]
fn invalid_handshake_version_and_wrong_id_are_reported() {
    let bad_version = host_with("echo", &[("FAKE_MODULE_MODE", "bad-version")]);
    let info = &bad_version.list()[0];
    match &info.health {
        Health::Unavailable(reason) => assert!(reason.contains("semver"), "{reason}"),
        other => panic!("expected unavailable, got {other:?}"),
    }

    let wrong_id = host_with("echo", &[("FAKE_MODULE_MODE", "wrong-id")]);
    let info = &wrong_id.list()[0];
    match &info.health {
        Health::Unavailable(reason) => {
            assert!(reason.contains("someone-else"), "{reason}");
            assert!(reason.contains("echo"), "{reason}");
        }
        other => panic!("expected unavailable, got {other:?}"),
    }
}

#[test]
fn hanging_call_times_out_and_does_not_wedge_host() {
    let mut registry = Registry::new();
    registry
        .register(Arc::new(ExternalModule::new(
            "hang",
            module_config("hang", &[("FAKE_MODULE_MODE", "hang-call")]),
        )))
        .expect("register hang");
    registry
        .register(Arc::new(ExternalModule::new(
            "other",
            module_config("other", &[("FAKE_MODULE_MODE", "normal")]),
        )))
        .expect("register other");
    let host = ModuleHost::new(Arc::new(registry));

    let started = Instant::now();
    let err = host
        .call_fetch("hang", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("hanging call must time out");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(2500),
        "timed out too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(6),
        "timed out too late: {elapsed:?}"
    );
    assert!(
        matches!(err, ModuleError::Unavailable(ref message) if message.contains("timed out") && message.contains("2.8s")),
        "unexpected timeout error (must show the effective 2.8s timeout): {err:?}"
    );

    let fetched = host
        .call_fetch("other", &Filter::default(), DEFAULT_TIMEOUT)
        .expect("healthy module still works after another module hangs");
    assert_eq!(fetched.items.len(), 3);
}

#[test]
fn crashing_call_returns_error_and_next_call_respawns() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with(
        "echo",
        &[
            ("FAKE_MODULE_MODE", "crash-call"),
            ("FAKE_MODULE_CALL_LOG", &log_value),
        ],
    );

    let first = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("crashing call must fail");
    match first {
        ModuleError::Unavailable(reason) => {
            assert!(reason.contains("exited unexpectedly"), "{reason}");
        }
        other => panic!("expected unavailable error, got {other:?}"),
    }

    let second = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("crashing call must fail again");
    assert!(matches!(second, ModuleError::Unavailable(_)));

    let lines = call_log_lines(&log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "hello").count(),
        2,
        "second call must lazily respawn the module: {lines:?}"
    );
}

#[test]
fn unavailable_health_reason_is_surfaced() {
    let host = host_with("echo", &[("FAKE_MODULE_UNAVAILABLE", "1")]);

    let modules = host.list();
    assert_eq!(modules.len(), 1);
    assert_eq!(
        modules[0].health,
        Health::Unavailable("fake cli missing".to_owned())
    );
}

#[test]
fn rejected_configure_maps_to_rejected_error() {
    let host = host_with("echo", &[("FAKE_MODULE_REJECT_CONFIG", "1")]);
    let config: toml::Value =
        toml::from_str("[modules.echo]\nsetting = \"x\"\n").expect("toml value");

    let err = host
        .call_configure("echo", &config, DEFAULT_TIMEOUT)
        .expect_err("configure should be rejected");
    match err {
        ModuleError::Rejected(message) => {
            assert!(message.contains("fake config rejected"), "{message}");
        }
        other => panic!("expected rejected error, got {other:?}"),
    }
}

#[test]
fn fetch_and_execute_module_errors_map_by_code() {
    let fetch_host = host_with("echo", &[("FAKE_MODULE_FETCH_FAIL", "1")]);
    let err = fetch_host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("fetch failure");
    match err {
        ModuleError::Unavailable(message) => assert!(message.contains("fake fetch failure")),
        other => panic!("expected unavailable, got {other:?}"),
    }

    let exec_host = host_with("echo", &[("FAKE_MODULE_EXECUTE_FAIL", "1")]);
    let err = exec_host
        .call_perform("echo", "comment", &json!({}), false, DEFAULT_TIMEOUT)
        .expect_err("execute failure");
    match err {
        ModuleError::Failed(message) => assert!(message.contains("fake execute failure")),
        other => panic!("expected failed, got {other:?}"),
    }
}

#[test]
fn registry_from_config_registers_external_modules_and_warns_on_bad_ids() {
    let mut config = hive_core::Config::default();
    config
        .modules
        .external
        .insert("echo".to_owned(), module_config("echo", &[]));
    config
        .modules
        .external
        .insert("Bad!".to_owned(), module_config("echo", &[]));
    let (registry, warnings) = hive_daemon::modules::registry_from_config(&config);
    let ids = registry.ids();
    assert!(ids.contains(&"demo".to_owned()), "{ids:?}");
    assert!(ids.contains(&"echo".to_owned()), "{ids:?}");
    assert!(!ids.contains(&"Bad!".to_owned()), "{ids:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Bad!"), "{warnings:?}");
}

#[test]
fn crash_start_handshake_failure_is_not_sticky_and_respawns() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with(
        "echo",
        &[
            ("FAKE_MODULE_MODE", "crash-start"),
            ("FAKE_MODULE_CALL_LOG", &log_value),
        ],
    );

    let first = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("crash-start must fail the first call");
    match &first {
        ModuleError::Unavailable(reason) => {
            assert!(reason.contains("exited"), "{reason}");
            assert!(!reason.contains("incompatible"), "{reason}");
            assert!(!reason.contains("semver"), "{reason}");
        }
        other => panic!("expected unavailable error, got {other:?}"),
    }

    let second = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("crash-start must be retried, not become sticky");
    match &second {
        ModuleError::Unavailable(reason) => {
            assert!(reason.contains("exited"), "{reason}");
            assert!(!reason.contains("incompatible"), "{reason}");
        }
        other => panic!("expected unavailable error, got {other:?}"),
    }

    let lines = call_log_lines(&log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "start").count(),
        2,
        "each call must spawn the module again: {lines:?}"
    );
}

#[test]
fn hang_start_times_out_and_next_call_respawns() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with(
        "echo",
        &[
            ("FAKE_MODULE_MODE", "hang-start"),
            ("FAKE_MODULE_CALL_LOG", &log_value),
        ],
    );

    let started = Instant::now();
    let first = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("hang-start must time out during handshake");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(2500),
        "handshake timed out too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "handshake timeout exceeded the call deadline: {elapsed:?}"
    );
    match &first {
        ModuleError::Unavailable(reason) => {
            assert!(reason.contains("timed out"), "{reason}");
            assert!(reason.contains("2.8s"), "{reason}");
            assert!(reason.contains("hello"), "{reason}");
        }
        other => panic!("expected unavailable timeout, got {other:?}"),
    }

    let second = host
        .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
        .expect_err("second call must spawn again and time out again");
    match &second {
        ModuleError::Unavailable(reason) => {
            assert!(reason.contains("timed out"), "{reason}");
            assert!(reason.contains("2.8s"), "{reason}");
        }
        other => panic!("expected unavailable timeout, got {other:?}"),
    }

    let lines = call_log_lines(&log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "start").count(),
        2,
        "second call must start a fresh process: {lines:?}"
    );
}

#[test]
fn hanging_module_respawns_after_timeout() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with(
        "echo",
        &[
            ("FAKE_MODULE_MODE", "hang-call"),
            ("FAKE_MODULE_CALL_LOG", &log_value),
        ],
    );

    for expected_hellos in 1..=2 {
        let err = host
            .call_fetch("echo", &Filter::default(), DEFAULT_TIMEOUT)
            .expect_err("hanging call must time out");
        assert!(
            matches!(err, ModuleError::Unavailable(ref message) if message.contains("timed out") && message.contains("2.8s")),
            "unexpected timeout error: {err:?}"
        );
        let lines = call_log_lines(&log);
        assert_eq!(
            lines.iter().filter(|line| line.as_str() == "hello").count(),
            expected_hellos,
            "timeout must drop the connection so the next call respawns: {lines:?}"
        );
    }
}

#[test]
fn large_stdin_write_to_hanging_module_respects_deadline_and_respawns() {
    let dir = TempDir::new().expect("tempdir");
    let log = dir.path().join("calls.log");
    let log_value = log.to_string_lossy().into_owned();
    let host = host_with(
        "echo",
        &[
            ("FAKE_MODULE_MODE", "hang-call"),
            ("FAKE_MODULE_CALL_LOG", &log_value),
        ],
    );
    let payload = json!({"text": "x".repeat(1024 * 1024)});

    let started = Instant::now();
    let err = host
        .call_perform("echo", "comment", &payload, true, DEFAULT_TIMEOUT)
        .expect_err("blocked stdin write must time out");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(2500),
        "timed out too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "blocked stdin write exceeded the call deadline: {elapsed:?}"
    );
    assert!(
        matches!(err, ModuleError::Unavailable(ref message) if message.contains("timed out") && message.contains("2.8s")),
        "unexpected timeout error: {err:?}"
    );

    let err = host
        .call_perform("echo", "comment", &json!({}), true, DEFAULT_TIMEOUT)
        .expect_err("next call must respawn and time out again");
    assert!(
        matches!(err, ModuleError::Unavailable(ref message) if message.contains("timed out") && message.contains("2.8s")),
        "unexpected timeout error: {err:?}"
    );
    let lines = call_log_lines(&log);
    assert_eq!(
        lines.iter().filter(|line| line.as_str() == "hello").count(),
        2,
        "blocked write timeout must drop the connection so the next call respawns: {lines:?}"
    );
}
