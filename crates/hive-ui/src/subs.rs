//! Subscriptions view model (spec §10, UC-10, T14).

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
    pub fn from_status(status: &SubsStatus, quota: &QuotaLog, now: i64) -> Self {
        let state = if status.active.is_some() {
            SubsState::Loaded
        } else {
            SubsState::Unknown
        };

        let badges: Vec<ReadinessBadge> = status
            .readiness
            .iter()
            .map(|item| ReadinessBadge {
                provider: item.provider.clone(),
                readiness: item.readiness,
                label: item.readiness.as_str().to_owned(),
                reason: item.reason.clone(),
            })
            .collect();

        let active_badge_red = match &status.active {
            None => false,
            Some(active) => {
                let readiness = status
                    .readiness
                    .iter()
                    .find(|item| item.provider == active.provider)
                    .map(|item| item.readiness)
                    .unwrap_or(Readiness::Unknown);
                readiness != Readiness::Ready || quota.has_recent_quota_error(&active.provider, now)
            }
        };

        Self {
            active: status.active.clone(),
            fallback: status.fallback.clone(),
            checked_at: status.checked_at,
            badges,
            active_badge_red,
            state,
        }
    }

    /// Human-readable active subscription label, e.g. `opencode-go · deepseek-v4.1-flash`.
    pub fn active_label(&self) -> Option<String> {
        self.active
            .as_ref()
            .map(|sub| format!("{} · {}", sub.provider, sub.model))
    }

    /// Human-readable fallback subscription label, if a fallback is configured.
    pub fn fallback_label(&self) -> Option<String> {
        self.fallback
            .as_ref()
            .map(|sub| format!("{} · {}", sub.provider, sub.model))
    }
}
