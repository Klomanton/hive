//! Subscription status: active/fallback subscriptions from pi files, provider readiness and
//! quota errors from the stream (spec §10, §6.1 `subs.status`, UC-10, T14).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;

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
        match self {
            Readiness::Ready => "ready",
            Readiness::NotReady => "not_ready",
            Readiness::Invalid => "invalid",
            Readiness::Unknown => "unknown",
        }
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
pub fn parse_model_cache(text: &str) -> Result<Subscription, SubsError> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    let object = value
        .as_object()
        .ok_or_else(|| SubsError::Schema("model cache must be a JSON object".to_owned()))?;
    let provider = object
        .get("provider")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SubsError::Schema("missing or non-string `provider`".to_owned()))?;
    let model = object
        .get("model")
        .and_then(|v| v.as_str())
        .ok_or_else(|| SubsError::Schema("missing or non-string `model`".to_owned()))?;
    Ok(Subscription {
        provider: provider.to_owned(),
        model: model.to_owned(),
    })
}

/// Raw entry in `providers`/`fallback`/`backup`/`route`: either an object or `"provider/model"`.
enum RawSub {
    Obj { provider: String, model: String },
    Line(String),
}

impl RawSub {
    fn into_subscription(self) -> Result<Subscription, SubsError> {
        match self {
            RawSub::Obj { provider, model } => Ok(Subscription { provider, model }),
            RawSub::Line(line) => {
                let (provider, model) = line.split_once('/').ok_or_else(|| {
                    SubsError::Schema(format!(
                        "subscription string `{line}` is not provider/model"
                    ))
                })?;
                if provider.is_empty() || model.is_empty() {
                    return Err(SubsError::Schema(format!(
                        "subscription string `{line}` is not provider/model"
                    )));
                }
                Ok(Subscription {
                    provider: provider.to_owned(),
                    model: model.to_owned(),
                })
            }
        }
    }
}

impl<'de> Deserialize<'de> for RawSub {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawSubVisitor;

        impl<'de> Visitor<'de> for RawSubVisitor {
            type Value = RawSub;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a subscription object or a \"provider/model\" string")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(RawSub::Line(value.to_owned()))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut provider: Option<String> = None;
                let mut model: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "provider" => provider = Some(map.next_value::<String>()?),
                        "model" => model = Some(map.next_value::<String>()?),
                        _ => {
                            let _: IgnoredAny = map.next_value()?;
                        }
                    }
                }
                let provider = provider.ok_or_else(|| de::Error::missing_field("provider"))?;
                let model = model.ok_or_else(|| de::Error::missing_field("model"))?;
                Ok(RawSub::Obj { provider, model })
            }
        }

        deserializer.deserialize_any(RawSubVisitor)
    }
}

/// `fallback`/`backup` value: one subscription or an array of subscriptions.
enum RawSubOrList {
    One(RawSub),
    Many(Vec<RawSub>),
}

impl<'de> Deserialize<'de> for RawSubOrList {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawSubOrListVisitor;

        impl<'de> Visitor<'de> for RawSubOrListVisitor {
            type Value = RawSubOrList;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a subscription or an array of subscriptions")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<RawSub>()? {
                    items.push(item);
                }
                Ok(RawSubOrList::Many(items))
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let item = RawSub::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(RawSubOrList::One(item))
            }
        }

        deserializer.deserialize_any(RawSubOrListVisitor)
    }
}

/// `route` table: values kept in document order (serde_json default maps reorder keys).
struct RouteTable(Vec<RawSub>);

impl<'de> Deserialize<'de> for RouteTable {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RouteTableVisitor;

        impl<'de> Visitor<'de> for RouteTableVisitor {
            type Value = RouteTable;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a route table object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(_key) = map.next_key::<String>()? {
                    items.push(map.next_value::<RawSub>()?);
                }
                Ok(RouteTable(items))
            }
        }

        deserializer.deserialize_any(RouteTableVisitor)
    }
}

/// Top-level `pipeline.json`: either an array or an object with `providers`, `fallback`,
/// `backup` and/or `route`.
enum RawPipeline {
    List(Vec<RawSub>),
    Map {
        providers: Vec<RawSub>,
        fallback: Option<RawSubOrList>,
        backup: Option<RawSubOrList>,
        route: Option<RouteTable>,
    },
}

impl<'de> Deserialize<'de> for RawPipeline {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct RawPipelineVisitor;

        impl<'de> Visitor<'de> for RawPipelineVisitor {
            type Value = RawPipeline;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a pipeline array or object")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<RawSub>()? {
                    items.push(item);
                }
                Ok(RawPipeline::List(items))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut providers = Vec::new();
                let mut fallback = None;
                let mut backup = None;
                let mut route = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "providers" => providers = map.next_value::<Vec<RawSub>>()?,
                        "fallback" => fallback = Some(map.next_value::<RawSubOrList>()?),
                        "backup" => backup = Some(map.next_value::<RawSubOrList>()?),
                        "route" => route = Some(map.next_value::<RouteTable>()?),
                        _ => {
                            let _: IgnoredAny = map.next_value()?;
                        }
                    }
                }
                Ok(RawPipeline::Map {
                    providers,
                    fallback,
                    backup,
                    route,
                })
            }
        }

        deserializer.deserialize_any(RawPipelineVisitor)
    }
}

fn push_subscription(
    out: &mut Vec<Subscription>,
    seen: &mut HashSet<String>,
    raw: RawSub,
) -> Result<(), SubsError> {
    let subscription = raw.into_subscription()?;
    if seen.insert(subscription.provider.clone()) {
        out.push(subscription);
    }
    Ok(())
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
pub fn parse_pipeline(text: &str) -> Result<Vec<Subscription>, SubsError> {
    let raw: RawPipeline = serde_json::from_str(text)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match raw {
        RawPipeline::List(items) => {
            for item in items {
                push_subscription(&mut out, &mut seen, item)?;
            }
        }
        RawPipeline::Map {
            providers,
            fallback,
            backup,
            route,
        } => {
            for item in providers {
                push_subscription(&mut out, &mut seen, item)?;
            }
            for extra in [fallback, backup].into_iter().flatten() {
                match extra {
                    RawSubOrList::One(item) => push_subscription(&mut out, &mut seen, item)?,
                    RawSubOrList::Many(items) => {
                        for item in items {
                            push_subscription(&mut out, &mut seen, item)?;
                        }
                    }
                }
            }
            if let Some(table) = route {
                for item in table.0 {
                    push_subscription(&mut out, &mut seen, item)?;
                }
            }
        }
    }
    Ok(out)
}

fn read_checked_at(text: &str) -> i64 {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return 0;
    };
    ["checkedAt", "checked_at"]
        .iter()
        .find_map(|key| value.get(*key))
        .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|n| n as i64)))
        .unwrap_or(0)
}

fn read_optional(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Loads subscriptions from the pi agent directory without failing on missing or invalid files.
///
/// Reads `pipeline-model-cache.json` for the active subscription and `checked_at`, and the
/// optional `pipeline.json` for the fallback (first provider different from the active one).
/// Missing files and invalid JSON are not errors: missing or unreadable cache yields `active =
/// None`, `checked_at = 0` (state `unknown`); this function never panics.
pub fn load_from_agent_dir(agent_dir: &Path) -> Subscriptions {
    let mut subs = Subscriptions::default();

    if let Some(text) = read_optional(&agent_dir.join("pipeline-model-cache.json")) {
        if let Ok(active) = parse_model_cache(&text) {
            subs.checked_at = read_checked_at(&text);
            subs.active = Some(active);
        }
    }

    if let Some(text) = read_optional(&agent_dir.join("pipeline.json")) {
        if let Ok(providers) = parse_pipeline(&text) {
            let active_provider = subs.active.as_ref().map(|sub| sub.provider.as_str());
            subs.fallback = providers
                .into_iter()
                .find(|sub| Some(sub.provider.as_str()) != active_provider);
        }
    }

    subs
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
pub fn parse_auth_check(stdout: &str) -> ProviderStatus {
    match serde_json::from_str::<serde_json::Value>(stdout) {
        Err(_) => ProviderStatus {
            provider: String::new(),
            readiness: Readiness::Invalid,
            reason: None,
        },
        Ok(value) => ProviderStatus {
            provider: value
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned(),
            readiness: parse_auth_check_json(&value),
            reason: value
                .get("reason")
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned),
        },
    }
}

/// Maps a parsed auth-check JSON value to readiness.
///
/// `ready` wins over `ok`; `true` is `Ready`, `false` is `NotReady`. A value with neither
/// boolean (or a non-boolean value) is `Unknown`.
pub fn parse_auth_check_json(value: &serde_json::Value) -> Readiness {
    let bool_to_readiness = |flag: bool| {
        if flag {
            Readiness::Ready
        } else {
            Readiness::NotReady
        }
    };
    if let Some(ready) = value.get("ready").and_then(|v| v.as_bool()) {
        return bool_to_readiness(ready);
    }
    if let Some(ok) = value.get("ok").and_then(|v| v.as_bool()) {
        return bool_to_readiness(ok);
    }
    Readiness::Unknown
}

/// Minimum interval between display-triggered auth checks per provider.
pub const AUTH_CHECK_TTL_SECS: i64 = 60;

/// Cached subscription status; auth checks for display are throttled per provider.
#[derive(Debug, Clone)]
pub struct SubsCache {
    /// pi agent directory containing the subscription files.
    agent_dir: PathBuf,
    /// Last auth check time per provider.
    last_checked: HashMap<String, i64>,
    /// Cached readiness per provider.
    readiness: HashMap<String, ProviderStatus>,
}

impl SubsCache {
    /// Creates a cache over the given pi agent directory.
    pub fn new(agent_dir: PathBuf) -> Self {
        Self {
            agent_dir,
            last_checked: HashMap::new(),
            readiness: HashMap::new(),
        }
    }

    /// Returns active/fallback subscriptions and provider readiness.
    ///
    /// The clock is injected as `now` (unix seconds). For each active/fallback provider the
    /// checker is called at most once per [`AUTH_CHECK_TTL_SECS`] unless `refresh` is `true`,
    /// which bypasses the throttle. Readiness entries for active/fallback providers are
    /// included in [`SubsStatus::readiness`].
    pub fn status(&mut self, refresh: bool, now: i64, checker: &dyn AuthCheck) -> SubsStatus {
        let subs = load_from_agent_dir(&self.agent_dir);

        let mut providers: Vec<String> = Vec::new();
        if let Some(active) = &subs.active {
            providers.push(active.provider.clone());
        }
        if let Some(fallback) = &subs.fallback {
            if !providers.iter().any(|p| p == &fallback.provider) {
                providers.push(fallback.provider.clone());
            }
        }

        let mut readiness = Vec::with_capacity(providers.len());
        for provider in providers {
            let due = refresh
                || self
                    .last_checked
                    .get(&provider)
                    .map(|last| now.saturating_sub(*last) >= AUTH_CHECK_TTL_SECS)
                    .unwrap_or(true);
            if due {
                let mut checked = checker.check(&provider);
                if checked.provider.is_empty() {
                    checked.provider = provider.clone();
                }
                self.last_checked.insert(provider.clone(), now);
                self.readiness.insert(provider.clone(), checked);
            }
            let status = self
                .readiness
                .get(&provider)
                .cloned()
                .unwrap_or_else(|| ProviderStatus {
                    provider: provider.clone(),
                    readiness: Readiness::Unknown,
                    reason: None,
                });
            readiness.push(status);
        }

        SubsStatus {
            active: subs.active,
            fallback: subs.fallback,
            checked_at: subs.checked_at,
            readiness,
        }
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
    errors: Vec<QuotaError>,
}

impl QuotaLog {
    /// Records a quota/balance error for `provider` at unix time `ts`.
    pub fn record(&mut self, provider: &str, reason: &str, ts: i64) {
        self.errors.push(QuotaError {
            provider: provider.to_owned(),
            reason: reason.to_owned(),
            ts,
        });
    }

    /// Errors within the last [`QUOTA_WINDOW_SECS`] relative to `now`, oldest first.
    ///
    /// An error at exactly `now - QUOTA_WINDOW_SECS` is still included; future timestamps are
    /// excluded.
    pub fn errors_since(&self, now: i64) -> Vec<QuotaError> {
        let lower_bound = now.saturating_sub(QUOTA_WINDOW_SECS);
        let mut errors: Vec<QuotaError> = self
            .errors
            .iter()
            .filter(|error| error.ts >= lower_bound && error.ts <= now)
            .cloned()
            .collect();
        errors.sort_by_key(|error| error.ts);
        errors
    }

    /// Whether `provider` has a quota error within the last 24 hours relative to `now`.
    pub fn has_recent_quota_error(&self, provider: &str, now: i64) -> bool {
        self.errors_since(now)
            .iter()
            .any(|error| error.provider == provider)
    }
}
