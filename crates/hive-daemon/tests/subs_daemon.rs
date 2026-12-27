//! Subscription status and console session error tests.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use hive_testkit::{subs_fixture, SandboxEnv};
use serde_json::json;

fn write_config(env: &SandboxEnv, agent_dir: &Path) {
    let status_file = env.state_dir().join("status.json");
    write_config_text(
        env,
        &format!(
            "[bar]\nstatus_file = \"{}\"\n\n[pi]\nagent_dir = \"{}\"\n",
            status_file.display(),
            agent_dir.display()
        ),
    );
}

fn write_config_text(env: &SandboxEnv, text: &str) {
    fs::write(env.config_dir().join("config.toml"), text).expect("write config");
}

fn copy_subs_fixtures(env: &SandboxEnv) -> PathBuf {
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    agent_dir
}

fn write_auth_script(dir: &Path, name: &str, stdout: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("create bin dir");
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{stdout}'\n")).expect("write script");
    let mut permissions = fs::metadata(&path).expect("script metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod script");
    path
}

/// `subs.status` runs `<pi_bin> auth check --provider <p> --json` and maps readiness.
#[test]
fn subs_status_uses_pi_auth_check_for_provider_readiness() {
    for (name, stdout, expected_readiness, expected_reason) in [
        ("pi-ready", r#"{"ready": true}"#, "ready", None),
        (
            "pi-not-ready",
            r#"{"ready": false, "reason": "expired"}"#,
            "not_ready",
            Some("expired"),
        ),
    ] {
        let env = SandboxEnv::new();
        let agent_dir = copy_subs_fixtures(&env);
        write_config(&env, &agent_dir);
        let bin_dir = env.root().join("bin");
        let script = write_auth_script(&bin_dir, name, stdout);
        let mut runtime = DaemonRuntime::start_with_pi(env, script, Vec::new());
        let mut conn = runtime.connect("subs-status");
        let result = conn.call_ok("subs.status", json!({"refresh": true}));
        assert_eq!(result["active"]["provider"], "opencode-go");
        assert_eq!(result["fallback"]["provider"], "qwen-token-plan-individual");
        let providers = result["providers"].as_array().expect("providers array");
        for provider in ["opencode-go", "qwen-token-plan-individual"] {
            let status = providers
                .iter()
                .find(|status| status["provider"] == provider)
                .unwrap_or_else(|| panic!("{provider} missing: {result}"));
            assert_eq!(
                status["readiness"], expected_readiness,
                "unexpected readiness for {provider}: {status}"
            );
            match expected_reason {
                Some(reason) => assert_eq!(status["reason"], reason),
                None => assert!(status["reason"].is_null()),
            }
        }
        runtime.shutdown();
    }
}

/// Console errors end the session `error` with `last_error`, but are not quota events.
#[test]
fn console_error_is_not_recorded_as_quota_error_or_subs_changed() {
    let env = SandboxEnv::new();
    let agent_dir = copy_subs_fixtures(&env);
    write_config(&env, &agent_dir);
    let mut runtime = DaemonRuntime::start(env, vec!["--exit-code".to_owned(), "3".to_owned()]);
    let mut subscriber = runtime.connect("subs-events");
    subscriber.call_ok("events.subscribe", json!({}));
    let mut conn = runtime.connect("subs-error");
    let project = tempfile::tempdir().expect("project tempdir");
    let id = create_session(
        &mut conn,
        &project.path().to_string_lossy(),
        json!({"model": "opencode-go/deepseek-v4.1-flash"}),
    );
    let summary = wait_for_state(&mut conn, &id, "error");
    assert_eq!(summary["last_error"], "pi exited with code 3");

    let result = conn.call_ok("subs.status", json!({}));
    let quota_errors = result["quota_errors"]
        .as_array()
        .expect("quota_errors array");
    assert!(
        quota_errors
            .iter()
            .all(|error| error["provider"] != "opencode-go"),
        "console exit must not be recorded as quota error: {result}"
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut saw_error_state = false;
    while std::time::Instant::now() < deadline && !saw_error_state {
        let event = subscriber.read_event();
        if event.event == "subs.changed" {
            panic!("console exit must not publish subs.changed: {event:?}");
        }
        if event.event == "session.state"
            && event.data["session_id"] == id.as_str()
            && event.data["state"] == "error"
        {
            saw_error_state = true;
        }
    }
    assert!(
        saw_error_state,
        "session.state error event was not published"
    );
    runtime.shutdown();
}
