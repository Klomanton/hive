//! Subscriptions view model (spec §10, UC-10, T14).
//!
//! Red specification skeleton: the view model types are final, behavior is filled in by T14.

use hive_core::subs::{QuotaLog, Readiness, SubsStatus, Subscription};

/// High-level state of the subscriptions page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsState {
    /// Cache files are missing or unreadable: show `unknown` without an error.
    Unknown,
    /// At least an active subscription was loaded.
    Loaded,
}

/// Readiness badge shown next to one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadinessBadge {
    pub provider: String,
    pub readiness: Readiness,
    /// Badge label: `ready`, `not_ready`, `invalid` or `unknown`.
    pub label: String,
    pub reason: Option<String>,
}

/// View model of the subscriptions page: active/fallback subscription, last check time,
/// per-provider readiness badges and the UC-10 red active badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubsView {
    pub active: Option<Subscription>,
    pub fallback: Option<Subscription>,
    /// Unix seconds of the last model-cache check; `0` when unknown.
    pub checked_at: i64,
    /// One badge per provider in [`SubsStatus::readiness`].
    pub badges: Vec<ReadinessBadge>,
    /// True when the active badge is red: a quota error within 24 h (UC-10) or readiness of
    /// the active provider is anything other than `ready`.
    pub active_badge_red: bool,
    pub state: SubsState,
}

impl SubsView {
    /// Builds the subscriptions view from core status, the quota log and the current unix time.
    pub fn from_status(_status: &SubsStatus, _quota: &QuotaLog, _now: i64) -> Self {
        todo!("T14: build the subscriptions view with badges and the UC-10 red active badge")
    }

    /// Human-readable active subscription label, e.g. `opencode-go · deepseek-v4.1-flash`.
    pub fn active_label(&self) -> Option<String> {
        todo!("T14: format the active subscription provider and model")
    }
}
