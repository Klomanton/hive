//! Subscription status: active/fallback subscriptions from pi files, provider readiness and
//! quota errors from the stream (spec §10, §6.1 `subs.status`, UC-10, T14).
//!
//! The code in this module is a red specification skeleton: types and signatures are final,
//! behavior is filled in by T14.

use std::path::{Path, PathBuf};

/// One provider/model pair, e.g. `opencode-go` / `deepseek-v4.1-flash`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Subscription {
    pub provider: String,
    pub model: String,
}

/// Active and optional fallback subscription plus the model-cache check timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Subscriptions {
    pub active: Option<Subscription>,
    pub fallback: Option<Subscription>,
    /// Unix seconds from `checkedAt` / `checked_at`; `0` means unknown.
    pub checked_at: i64,
}

/// Readiness of one provider reported by `pi auth check --provider <p> --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    Ready,
    NotReady,
    Invalid,
    Unknown,
}

impl Readiness {
    /// Display label used by the UI and IPC: `ready`, `not_ready`, `invalid` or `unknown`.
    pub fn as_str(&self) -> &'static str {
        todo!("T14: map readiness to ready/not_ready/invalid/unknown")
    }
}

/// Readiness of one provider, as shown in `subs.status` and the subscriptions page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderStatus {
    pub provider: String,
    pub readiness: Readiness,
    /// Human-readable failure reason from `pi auth check`, if any.
    pub reason: Option<String>,
}

/// Errors of parsing pi subscription files and auth-check output.
#[derive(Debug, thiserror::Error)]
pub enum SubsError {
    #[error("cannot read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid subscription JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("missing subscription file: {0}")]
    MissingFile(String),
    #[error("invalid subscription data: {0}")]
    Schema(String),
}

/// Parses `~/.pi/agent/pipeline-model-cache.json`.
///
/// Accepted schema: a JSON object with string `provider` and `model`. An optional
/// `checkedAt` / `checked_at` unix-seconds number is ignored here (the timestamp is read by
/// [`load_from_agent_dir`]); unknown keys are ignored.
pub fn parse_model_cache(_text: &str) -> Result<Subscription, SubsError> {
    todo!("T14: parse provider and model from pipeline-model-cache.json")
}

/// Parses optional `~/.pi/agent/pipeline.json` into an ordered, deduplicated provider list.
///
/// Accepted shapes (unknown keys ignored):
/// - a top-level JSON array of `{"provider": "...", "model": "..."}` objects;
/// - an object with `providers: [...]` (same objects, or `"provider/model"` strings);
/// - an object with a `fallback` and/or `backup` object (or array of objects) appended after
///   `providers`;
/// - an object with a `route` table object whose values are `{"provider", "model"}` objects or
///   `"provider/model"` strings, visited in table order.
///
/// Duplicate provider entries are removed keeping the first occurrence.
pub fn parse_pipeline(_text: &str) -> Result<Vec<Subscription>, SubsError> {
    todo!("T14: parse pipeline.json providers, fallback/backup and route table")
}

/// Loads subscriptions from the pi agent directory without failing on missing or invalid files.
///
/// Reads `pipeline-model-cache.json` for the active subscription and `checked_at`, and the
/// optional `pipeline.json` for the fallback (first provider different from the active one).
/// Missing files and invalid JSON are not errors: missing or unreadable cache yields `active =
/// None`, `checked_at = 0` (state `unknown`); this function never panics.
pub fn load_from_agent_dir(_agent_dir: &Path) -> Subscriptions {
    todo!("T14: load active/fallback subscriptions from the pi agent directory")
}

/// Runs a provider readiness check (`pi auth check --provider <p> --json`).
pub trait AuthCheck {
    /// Returns readiness for `provider`; exec failures and missing binaries are `Unknown`.
    fn check(&self, provider: &str) -> ProviderStatus;
}

/// Parses stdout of `pi auth check --provider <p> --json`.
///
/// Accepts `{"ready": true}` / `{"ready": false, "reason": "..."}`, with `{"ok": bool}` as a
/// fallback shape; optional `provider` and `reason` strings are copied into the result.
/// Malformed JSON yields `Invalid`; JSON without a recognized boolean yields `Unknown`.
/// The provider field is empty when stdout does not name one (the caller fills it in).
pub fn parse_auth_check(_stdout: &str) -> ProviderStatus {
    todo!("T14: parse pi auth check JSON output")
}

/// Maps a parsed auth-check JSON value to readiness.
///
/// `ready` wins over `ok`; `true` is `Ready`, `false` is `NotReady`. A value with neither
/// boolean (or a non-boolean value) is `Unknown`.
pub fn parse_auth_check_json(_value: &serde_json::Value) -> Readiness {
    todo!("T14: map auth check JSON ready/ok fields to readiness")
}

/// Minimum interval between display-triggered auth checks per provider.
pub const AUTH_CHECK_TTL_SECS: i64 = 60;

/// Cached subscription status; auth checks for display are throttled per provider.
#[derive(Debug, Clone)]
pub struct SubsCache {
    /// pi agent directory containing the subscription files.
    _agent_dir: PathBuf,
    // T14 adds per-provider last-check timestamps and cached readiness here.
}

impl SubsCache {
    /// Creates a cache over the given pi agent directory.
    pub fn new(_agent_dir: PathBuf) -> Self {
        todo!("T14: create the subscription status cache")
    }

    /// Returns active/fallback subscriptions and provider readiness.
    ///
    /// The clock is injected as `now` (unix seconds). For each active/fallback provider the
    /// checker is called at most once per [`AUTH_CHECK_TTL_SECS`] unless `refresh` is `true`,
    /// which bypasses the throttle. Readiness entries for active/fallback providers are
    /// included in [`SubsStatus::readiness`].
    pub fn status(&mut self, _refresh: bool, _now: i64, _checker: &dyn AuthCheck) -> SubsStatus {
        todo!("T14: throttle provider auth checks and build SubsStatus")
    }
}

/// Status returned by [`SubsCache::status`] and the `subs.status` IPC method.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SubsStatus {
    pub active: Option<Subscription>,
    pub fallback: Option<Subscription>,
    pub checked_at: i64,
    /// Readiness entries, including active and fallback providers.
    pub readiness: Vec<ProviderStatus>,
}

/// One quota/balance error observed in a pi stream.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuotaError {
    pub provider: String,
    pub reason: String,
    pub ts: i64,
}

/// Window of quota errors shown in the UI.
pub const QUOTA_WINDOW_SECS: i64 = 86_400;

/// In-memory log of quota/balance errors from session streams.
#[derive(Debug, Clone, Default)]
pub struct QuotaLog {
    /// Recorded errors, filtered to the 24 h window on read.
    _errors: Vec<QuotaError>,
}

impl QuotaLog {
    /// Records a quota/balance error for `provider` at unix time `ts`.
    pub fn record(&mut self, _provider: &str, _reason: &str, _ts: i64) {
        todo!("T14: record a quota error with provider, reason and timestamp")
    }

    /// Errors within the last [`QUOTA_WINDOW_SECS`] relative to `now`, oldest first.
    ///
    /// An error at exactly `now - QUOTA_WINDOW_SECS` is still included; future timestamps are
    /// excluded.
    pub fn errors_since(&self, _now: i64) -> Vec<QuotaError> {
        todo!("T14: return quota errors from the last 24 hours")
    }

    /// Whether `provider` has a quota error within the last 24 hours relative to `now`.
    pub fn has_recent_quota_error(&self, _provider: &str, _now: i64) -> bool {
        todo!("T14: report whether a provider had a quota error in the last 24 hours")
    }
}
