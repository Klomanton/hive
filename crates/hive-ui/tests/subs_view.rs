use std::fs;
use std::path::Path;

use hive_core::subs::{
    load_from_agent_dir, ProviderStatus, QuotaLog, Readiness, SubsStatus, Subscription,
    QUOTA_WINDOW_SECS,
};
use hive_testkit::subs_fixture;
use hive_ui::subs::{SubsState, SubsView};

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

fn provider_status(provider: &str, readiness: Readiness, reason: Option<&str>) -> ProviderStatus {
    ProviderStatus {
        provider: provider.to_owned(),
        readiness,
        reason: reason.map(str::to_owned),
    }
}

/// Spec §10: the view shows active subscription + model, fallback, checked_at and readiness
/// badges built from the fixture files. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn view_shows_active_fallback_checked_at_and_badges() {
    let dir = tempfile::tempdir().expect("tempdir");
    copy_subs_fixtures(dir.path());
    let loaded = load_from_agent_dir(dir.path());
    assert_eq!(loaded.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(
        loaded.fallback,
        Some(sub(FALLBACK_PROVIDER, FALLBACK_MODEL))
    );

    let status = SubsStatus {
        active: loaded.active,
        fallback: loaded.fallback,
        checked_at: loaded.checked_at,
        readiness: vec![
            provider_status(ACTIVE_PROVIDER, Readiness::Ready, None),
            provider_status(FALLBACK_PROVIDER, Readiness::NotReady, Some("expired")),
        ],
    };
    let view = SubsView::from_status(&status, &QuotaLog::default(), 1_765_000_000);

    assert_eq!(view.active, Some(sub(ACTIVE_PROVIDER, ACTIVE_MODEL)));
    assert_eq!(view.fallback, Some(sub(FALLBACK_PROVIDER, FALLBACK_MODEL)));
    assert_eq!(view.checked_at, 1_764_999_000);
    assert_eq!(view.state, SubsState::Loaded);
    assert!(!view.active_badge_red);
    assert_eq!(view.badges.len(), 2);
    assert_eq!(view.badges[0].provider, ACTIVE_PROVIDER);
    assert_eq!(view.badges[0].label, "ready");
    assert_eq!(view.badges[1].provider, FALLBACK_PROVIDER);
    assert_eq!(view.badges[1].label, "not_ready");
    assert_eq!(view.badges[1].reason.as_deref(), Some("expired"));
}

/// Spec §10: readiness badges use ready/not_ready/invalid/unknown labels. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn badges_render_all_four_readiness_labels() {
    let active = sub(ACTIVE_PROVIDER, ACTIVE_MODEL);
    let status = SubsStatus {
        active: Some(active.clone()),
        fallback: None,
        checked_at: 1_764_999_000,
        readiness: vec![
            provider_status("p-ready", Readiness::Ready, None),
            provider_status("p-not-ready", Readiness::NotReady, None),
            provider_status("p-invalid", Readiness::Invalid, Some("bad json")),
            provider_status("p-unknown", Readiness::Unknown, None),
        ],
    };
    let view = SubsView::from_status(&status, &QuotaLog::default(), 1_765_000_000);
    let labels: Vec<&str> = view
        .badges
        .iter()
        .map(|badge| badge.label.as_str())
        .collect();
    assert_eq!(labels, vec!["ready", "not_ready", "invalid", "unknown"]);
    // Active provider is not in the readiness list, so it is unknown and the badge is red.
    assert_eq!(view.active, Some(active));
    assert!(view.active_badge_red);
}

/// UC-10: the active badge turns red on a recent quota error or non-ready readiness. Red
/// skeleton.
#[test]
#[ignore = "blocked by T14"]
fn active_badge_is_red_on_quota_error_or_not_ready() {
    let active = sub(ACTIVE_PROVIDER, ACTIVE_MODEL);
    let ready_status = SubsStatus {
        active: Some(active.clone()),
        fallback: None,
        checked_at: 1_764_999_000,
        readiness: vec![provider_status(ACTIVE_PROVIDER, Readiness::Ready, None)],
    };
    assert!(!SubsView::from_status(&ready_status, &QuotaLog::default(), 20_000).active_badge_red);

    let not_ready_status = SubsStatus {
        active: Some(active.clone()),
        fallback: None,
        checked_at: 1_764_999_000,
        readiness: vec![provider_status(
            ACTIVE_PROVIDER,
            Readiness::NotReady,
            Some("insufficient balance"),
        )],
    };
    assert!(
        SubsView::from_status(&not_ready_status, &QuotaLog::default(), 20_000).active_badge_red
    );

    let mut quota = QuotaLog::default();
    quota.record(ACTIVE_PROVIDER, "insufficient balance", 10_000);
    assert!(
        SubsView::from_status(&ready_status, &quota, 10_000 + QUOTA_WINDOW_SECS).active_badge_red
    );
    assert!(
        !SubsView::from_status(&ready_status, &quota, 10_000 + QUOTA_WINDOW_SECS + 1)
            .active_badge_red
    );
}

/// Plan T14: missing files produce the Unknown state without an error. Red skeleton.
#[test]
#[ignore = "blocked by T14"]
fn missing_files_render_unknown_state_without_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let loaded = load_from_agent_dir(dir.path());
    let status = SubsStatus {
        active: loaded.active,
        fallback: loaded.fallback,
        checked_at: loaded.checked_at,
        readiness: Vec::new(),
    };
    let view = SubsView::from_status(&status, &QuotaLog::default(), 1_765_000_000);

    assert_eq!(view.state, SubsState::Unknown);
    assert_eq!(view.active, None);
    assert_eq!(view.fallback, None);
    assert_eq!(view.checked_at, 0);
    assert!(view.badges.is_empty());
    assert!(!view.active_badge_red);
}
