use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use hive_core::subs::{
    load_from_agent_dir, parse_auth_check, parse_auth_check_json, parse_model_cache,
    parse_pipeline, AuthCheck, ProviderStatus, QuotaError, QuotaLog, Readiness, SubsCache,
    Subscription, Subscriptions, AUTH_CHECK_TTL_SECS, QUOTA_WINDOW_SECS,
};
use hive_testkit::subs_fixture;
use serde_json::json;

const ACTIVE_PROVIDER: &str = "opencode-go";
const ACTIVE_MODEL: &str = "deepseek-v4.1-flash";
const FALLBACK_PROVIDER: &str = "qwen-token-plan-individual";
const FALLBACK_MODEL: &str = "deepseek-v4.1-flash-1017";

fn sub(provider: &str, model: &str) -> Subscription {
    Subscription {
        provider: provider.to_owned(),
        model: model.to_owned(),
    }
}

fn copy_subs_fixtures(dir: &Path) {
    for name in ["pipeline-model-cache.json", "pipeline.json"] {
        fs::copy(subs_fixture(name), dir.join(name)).expect("copy subs fixture");
    }
}

/// Spec §10: `pipeline-model-cache.json` carries the active provider, model and checkedAt.
/// Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn parse_model_cache_reads_fixture() {
    let text =
        fs::read_to_string(subs_fixture("pipeline-model-cache.json")).expect("read model cache");
    let active = parse_model_cache(&text).expect("parse model cache");
    assert_eq!(active, sub(ACTIVE_PROVIDER, ACTIVE_MODEL));
}

/// Spec §10: `pipeline.json` tolerates array, providers, fallback/backup and route table shapes.
/// Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn parse_pipeline_accepts_documented_shapes() {
    let array = r#"[
        {"provider": "a", "model": "m1"},
        {"provider": "b", "model": "m2"}
    ]"#;
    assert_eq!(
        parse_pipeline(array).expect("array shape"),
        vec![sub("a", "m1"), sub("b", "m2")]
    );

    let providers = r#"{
        "providers": [
            {"provider": "a", "model": "m1"},
            {"provider": "b", "model": "m2"}
        ]
    }"#;
    assert_eq!(
        parse_pipeline(providers).expect("providers shape"),
        vec![sub("a", "m1"), sub("b", "m2")]
    );

    let fallback = r#"{
        "providers": [{"provider": "a", "model": "m1"}],
        "fallback": {"provider": "b", "model": "m2"}
    }"#;
    assert_eq!(
        parse_pipeline(fallback).expect("fallback shape"),
        vec![sub("a", "m1"), sub("b", "m2")]
    );

    let backup = r#"{
        "backup": {"provider": "b", "model": "m2"}
    }"#;
    assert_eq!(
        parse_pipeline(backup).expect("backup shape"),
        vec![sub("b", "m2")]
    );

    let route = r#"{
        "route": {
            "planner": {"provider": "a", "model": "m1"},
            "coder": {"provider": "b", "model": "m2"}
        }
    }"#;
    assert_eq!(
        parse_pipeline(route).expect("route shape"),
        vec![sub("a", "m1"), sub("b", "m2")]
    );

    let fixture = fs::read_to_string(subs_fixture("pipeline.json")).expect("read pipeline fixture");
    let ordered = parse_pipeline(&fixture).expect("parse pipeline fixture");
    assert_eq!(ordered.first(), Some(&sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(
        ordered.get(1),
        Some(&sub(FALLBACK_PROVIDER, FALLBACK_MODEL))
    );
}

/// Spec §10: loading a temp agent dir gives active + fallback + checked_at. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn load_from_agent_dir_reads_active_fallback_and_checked_at() {
    let dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(dir.path());

    let subs = load_from_agent_dir(dir.path());
    assert_eq!(subs.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(subs.fallback, Some(sub(FALLBACK_PROVIDER, FALLBACK_MODEL)));
    assert_eq!(subs.checked_at, 1_764_999_000);
}

/// Spec §10 / plan T14: missing files yield an unknown state and never fail. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn load_from_agent_dir_missing_files_is_unknown_without_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let subs = load_from_agent_dir(dir.path());
    assert_eq!(subs, Subscriptions::default());
    assert_eq!(subs.active, None);
    assert_eq!(subs.fallback, None);
    assert_eq!(subs.checked_at, 0);
}

/// Spec §10 / plan T14: invalid JSON yields no active subscription and never panics. Red
/// skeleton.
#[test]
#[ignore = "blocked by T14"]
fn load_from_agent_dir_invalid_json_is_unknown_without_panic() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("pipeline-model-cache.json"), "{not json").expect("write cache");
    fs::write(dir.path().join("pipeline.json"), "not json").expect("write pipeline");

    let subs = load_from_agent_dir(dir.path());
    assert_eq!(subs.active, None);
    assert_eq!(subs.fallback, None);
    assert_eq!(subs.checked_at, 0);
}

/// Spec §10: auth check JSON maps to ready/not_ready/invalid/unknown. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn parse_auth_check_maps_readiness_states() {
    let ready = parse_auth_check(r#"{"ready": true}"#);
    assert_eq!(ready.readiness, Readiness::Ready);
    assert_eq!(ready.reason, None);

    let not_ready = parse_auth_check(r#"{"ready": false, "reason": "token expired"}"#);
    assert_eq!(not_ready.readiness, Readiness::NotReady);
    assert_eq!(not_ready.reason.as_deref(), Some("token expired"));

    let ok_fallback = parse_auth_check(r#"{"ok": true}"#);
    assert_eq!(ok_fallback.readiness, Readiness::Ready);

    let invalid = parse_auth_check("not json");
    assert_eq!(invalid.readiness, Readiness::Invalid);

    assert_eq!(
        parse_auth_check(r#"{"wat": true}"#).readiness,
        Readiness::Unknown
    );
    assert_eq!(parse_auth_check_json(&json!({})), Readiness::Unknown);

    assert_eq!(Readiness::Ready.as_str(), "ready");
    assert_eq!(Readiness::NotReady.as_str(), "not_ready");
    assert_eq!(Readiness::Invalid.as_str(), "invalid");
    assert_eq!(Readiness::Unknown.as_str(), "unknown");
}

#[derive(Default)]
struct CountingChecker {
    calls: RefCell<HashMap<String, usize>>,
}

impl CountingChecker {
    fn count(&self, provider: &str) -> usize {
        self.calls
            .borrow()
            .get(provider)
            .copied()
            .unwrap_or_default()
    }
}

impl AuthCheck for CountingChecker {
    fn check(&self, provider: &str) -> ProviderStatus {
        *self
            .calls
            .borrow_mut()
            .entry(provider.to_owned())
            .or_insert(0) += 1;
        ProviderStatus {
            provider: provider.to_owned(),
            readiness: Readiness::Ready,
            reason: None,
        }
    }
}

/// Spec §10: display auth checks are throttled to once per 60 s per provider, `refresh`
/// bypasses the throttle and active/fallback readiness is included. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn subscache_throttles_checks_to_ttl_and_refresh_bypasses_it() {
    assert_eq!(AUTH_CHECK_TTL_SECS, 60);
    let dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(dir.path());
    let mut cache = SubsCache::new(dir.path().to_path_buf());
    let checker = CountingChecker::default();

    let first = cache.status(false, 1_000, &checker);
    assert_eq!(first.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(first.fallback, Some(sub(FALLBACK_PROVIDER, FALLBACK_MODEL)));
    assert_eq!(checker.count(ACTIVE_PROVIDER), 1);
    assert_eq!(checker.count(FALLBACK_PROVIDER), 1);
    assert!(first
        .readiness
        .iter()
        .any(|status| status.provider == ACTIVE_PROVIDER));
    assert!(first
        .readiness
        .iter()
        .any(|status| status.provider == FALLBACK_PROVIDER));

    let _within_window = cache.status(false, 1_000 + AUTH_CHECK_TTL_SECS - 1, &checker);
    assert_eq!(checker.count(ACTIVE_PROVIDER), 1);
    assert_eq!(checker.count(FALLBACK_PROVIDER), 1);

    let _after_window = cache.status(false, 1_000 + AUTH_CHECK_TTL_SECS + 1, &checker);
    assert_eq!(checker.count(ACTIVE_PROVIDER), 2);
    assert_eq!(checker.count(FALLBACK_PROVIDER), 2);

    let _refreshed = cache.status(true, 1_000 + AUTH_CHECK_TTL_SECS + 2, &checker);
    assert_eq!(checker.count(ACTIVE_PROVIDER), 3);
    assert_eq!(checker.count(FALLBACK_PROVIDER), 3);
}

/// Spec §10: quota errors are kept for 24 h and drive the red active badge (UC-10). Red
/// skeleton.
#[test]
#[ignore = "blocked by T14"]
fn quota_log_keeps_errors_for_24_hours() {
    assert_eq!(QUOTA_WINDOW_SECS, 86_400);
    let ts = 10_000;
    let mut log = QuotaLog::default();
    log.record(FALLBACK_PROVIDER, "insufficient balance", ts);

    assert!(log.has_recent_quota_error(FALLBACK_PROVIDER, ts));
    assert!(log.has_recent_quota_error(FALLBACK_PROVIDER, ts + QUOTA_WINDOW_SECS));
    assert!(!log.has_recent_quota_error(FALLBACK_PROVIDER, ts + QUOTA_WINDOW_SECS + 1));
    assert!(!log.has_recent_quota_error(ACTIVE_PROVIDER, ts));

    assert_eq!(
        log.errors_since(ts + QUOTA_WINDOW_SECS),
        vec![QuotaError {
            provider: FALLBACK_PROVIDER.to_owned(),
            reason: "insufficient balance".to_owned(),
            ts,
        }]
    );
    assert!(log.errors_since(ts + QUOTA_WINDOW_SECS + 1).is_empty());
}
