//! `subs.status` subscription/readiness tests.

mod common;

use std::fs;

use common::*;
use hive_core::subs::load_from_agent_dir;
use hive_testkit::{subs_fixture, SandboxEnv};
use serde_json::json;

const ACTIVE_PROVIDER: &str = "opencode-go";
const ACTIVE_MODEL: &str = "deepseek-v4.1-flash";
const FALLBACK_PROVIDER: &str = "qwen-token-plan-individual";
const FALLBACK_MODEL: &str = "deepseek-v4.1-flash-1017";
const READINESS_LABELS: [&str; 4] = ["ready", "not_ready", "invalid", "unknown"];

#[test]
fn subs_status_reports_active_fallback_and_provider_readiness() {
    let env = SandboxEnv::new();
    let agent_dir = env.root().join("agent");
    fs::create_dir_all(&agent_dir).expect("create agent dir");
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), agent_dir.join(name)).expect("copy subs fixture");
    }
    write_config(
        &env,
        &format!("[pi]\nagent_dir = \"{}\"\n", agent_dir.display()),
    );

    let expected = load_from_agent_dir(&agent_dir);
    assert_eq!(
        expected.active.as_ref().map(|sub| sub.provider.as_str()),
        Some(ACTIVE_PROVIDER)
    );
    assert_eq!(
        expected.fallback.as_ref().map(|sub| sub.provider.as_str()),
        Some(FALLBACK_PROVIDER)
    );
    assert_eq!(expected.checked_at, 1_764_999_000);

    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("subs-status");
    let result = conn.call_ok("subs.status", json!({"refresh": true}));
    assert_eq!(result["active"]["provider"], ACTIVE_PROVIDER);
    assert_eq!(result["active"]["model"], ACTIVE_MODEL);
    assert_eq!(result["fallback"]["provider"], FALLBACK_PROVIDER);
    assert_eq!(result["fallback"]["model"], FALLBACK_MODEL);
    assert_eq!(result["checked_at"], 1_764_999_000);

    let providers = result["providers"]
        .as_array()
        .unwrap_or_else(|| panic!("providers must be an array: {result}"));
    assert!(!providers.is_empty());
    for status in providers {
        let provider = status["provider"]
            .as_str()
            .unwrap_or_else(|| panic!("provider status needs a provider: {status}"));
        let readiness = status["readiness"]
            .as_str()
            .unwrap_or_else(|| panic!("provider status needs readiness: {status}"));
        assert!(
            READINESS_LABELS.contains(&readiness),
            "unexpected readiness `{readiness}` for {provider}"
        );
        assert!(status["reason"].is_null() || status["reason"].is_string());
    }
    for expected_provider in [ACTIVE_PROVIDER, FALLBACK_PROVIDER] {
        assert!(
            providers
                .iter()
                .any(|status| status["provider"] == expected_provider),
            "provider {expected_provider} missing: {result}"
        );
    }
    runtime.shutdown();
}

#[test]
fn subs_status_missing_agent_dir_returns_nulls_and_unknown() {
    let env = SandboxEnv::new();
    let missing_agent_dir = env.root().join("agent-missing");
    write_config(
        &env,
        &format!("[pi]\nagent_dir = \"{}\"\n", missing_agent_dir.display()),
    );

    let expected = load_from_agent_dir(&missing_agent_dir);
    assert_eq!(expected.active, None);
    assert_eq!(expected.fallback, None);
    assert_eq!(expected.checked_at, 0);

    let mut runtime = DaemonRuntime::start(env, Vec::new());
    let mut conn = runtime.connect("subs-status-missing");
    let result = conn.call_ok("subs.status", json!({}));
    assert!(result["active"].is_null());
    assert!(result["fallback"].is_null());
    assert_eq!(result["checked_at"], 0);
    let providers = result["providers"].as_array().expect("providers array");
    for status in providers {
        assert_eq!(status["readiness"], "unknown");
    }
    runtime.shutdown();
}
