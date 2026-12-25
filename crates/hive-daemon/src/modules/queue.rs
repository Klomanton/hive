//! Sequential module action queue with rate limiting and audit, see spec §9.2 and plan T74.
//!
//! Actions run strictly in submit order, one at a time. A sliding one-minute window per
//! `(module, action)` honours `ActionSpec::rate_limit_per_min`; when the window is full the
//! action stays queued until `next_eligible_ms`. Every attempt is recorded in `module_actions`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use hive_mod_api::{idempotency_key, ActionResult, Item, ModuleError};
use hive_store::{ModuleActionStatus, NewModuleAction, Store};
use serde_json::{json, Value};

use crate::modules::host::{ModuleHost, DEFAULT_TIMEOUT};

/// Width of the sliding rate-limit window in milliseconds (one minute).
const RATE_WINDOW_MS: u64 = 60_000;

/// Hook invoked with the module id after a successful non-dry-run write.
pub type WriteHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Logging hook used for non-fatal store errors.
pub type LogHook = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Time source for the action queue and its audit timestamps.
pub trait QueueClock: Send + Sync {
    /// Current time in milliseconds since the Unix epoch.
    fn now_ms(&self) -> u64;
}

/// Wall-clock implementation of [`QueueClock`].
#[derive(Debug, Default)]
pub struct SystemClock;

impl QueueClock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// One action waiting for confirmation/execution by the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedAction {
    pub module: String,
    pub item_id: String,
    pub action: String,
    pub payload: Value,
    pub dry_run: bool,
    pub idempotency_key: Option<String>,
}

impl QueuedAction {
    /// Creates a queued action without an idempotency key.
    pub fn new(
        module: impl Into<String>,
        item_id: impl Into<String>,
        action: impl Into<String>,
        payload: Value,
        dry_run: bool,
    ) -> Self {
        Self {
            module: module.into(),
            item_id: item_id.into(),
            action: action.into(),
            payload,
            dry_run,
            idempotency_key: None,
        }
    }

    /// Sets the idempotency key of the action.
    pub fn with_idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }
}

/// Outcome of submitting, cancelling or executing a queued action.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueOutcome {
    pub module: String,
    pub item_id: String,
    pub action: String,
    pub status: ModuleActionStatus,
    /// True while the action is still waiting in the queue.
    pub queued: bool,
    /// Audit row id in `module_actions`, when recorded.
    pub audit_id: Option<i64>,
    /// Module result for successful or dry-run executions.
    pub result: Option<ActionResult>,
    /// Failure reason for failed executions.
    pub error: Option<String>,
}

struct PendingAction {
    action: QueuedAction,
    rate_limit_per_min: Option<u32>,
}

/// Sequential action queue backed by the store audit table.
///
/// `submit` resolves `rate_limit_per_min` and `idempotent_per` from the module's `ActionSpec`
/// via the host and enqueues the action; `drain` executes eligible actions in order.
/// Re-submitting an action with the same idempotency key while it is still pending or already
/// `done` returns the existing outcome without enqueueing or calling `perform` twice.
pub struct ActionQueue {
    store: Arc<Mutex<Store>>,
    host: Arc<ModuleHost>,
    clock: Arc<dyn QueueClock>,
    pending: VecDeque<PendingAction>,
    windows: HashMap<(String, String), VecDeque<u64>>,
    last_now_ms: u64,
    write_hook: Option<WriteHook>,
    logger: Option<LogHook>,
}

impl ActionQueue {
    /// Builds a queue over the shared store, the module host and a clock.
    pub fn new(
        store: Arc<Mutex<Store>>,
        host: Arc<ModuleHost>,
        clock: Arc<dyn QueueClock>,
    ) -> Self {
        Self {
            store,
            host,
            clock,
            pending: VecDeque::new(),
            windows: HashMap::new(),
            last_now_ms: 0,
            write_hook: None,
            logger: None,
        }
    }

    /// Installs a hook called after each successful non-dry-run write.
    pub fn with_write_hook(mut self, hook: WriteHook) -> Self {
        self.write_hook = Some(hook);
        self
    }

    /// Installs a logger called for non-fatal store errors.
    pub fn with_logger(mut self, logger: LogHook) -> Self {
        self.logger = Some(logger);
        self
    }

    /// Returns the existing outcome when `key` is pending or already `done`.
    ///
    /// Failed, skipped and proposed audit rows are not short-circuited so a manual retry can
    /// update the existing row through the unique idempotency index.
    fn existing_outcome(
        &self,
        action: &QueuedAction,
        key: &str,
    ) -> Result<Option<QueueOutcome>, ModuleError> {
        if let Some(pending) = self
            .pending
            .iter()
            .find(|pending| pending.action.idempotency_key.as_deref() == Some(key))
        {
            return Ok(Some(QueueOutcome {
                module: pending.action.module.clone(),
                item_id: pending.action.item_id.clone(),
                action: pending.action.action.clone(),
                status: ModuleActionStatus::Proposed,
                queued: true,
                audit_id: None,
                result: None,
                error: None,
            }));
        }

        let store = crate::lock(&self.store);
        let existing = store
            .module_actions(Some(&action.module))
            .map_err(|err| {
                ModuleError::Failed(format!(
                    "cannot read module action audit for `{}`: {err}",
                    action.module
                ))
            })?
            .into_iter()
            .find(|row| row.idempotency_key.as_deref() == Some(key));
        if let Some(row) = existing {
            if row.status == ModuleActionStatus::Done {
                let result = row
                    .response
                    .as_ref()
                    .and_then(|value| serde_json::from_value::<ActionResult>(value.clone()).ok());
                return Ok(Some(QueueOutcome {
                    module: row.module,
                    item_id: row.item_id,
                    action: row.action,
                    status: ModuleActionStatus::Done,
                    queued: false,
                    audit_id: Some(row.id),
                    result,
                    error: None,
                }));
            }
        }
        Ok(None)
    }

    /// Enqueues one action, or returns the existing/queued outcome for a duplicate key.
    ///
    /// When the caller did not supply `QueuedAction::idempotency_key`, the §9.2 key is derived
    /// from the resolved `ActionSpec::idempotent_per`: `"day"` uses the current UTC date, and
    /// `"session"` also uses the UTC date because the queue has no session context (documented
    /// approximation). `None` (`once`) uses the constant `"once"` scope.
    pub fn submit(&mut self, mut action: QueuedAction) -> Result<QueueOutcome, ModuleError> {
        if let Some(key) = action.idempotency_key.clone() {
            if let Some(existing) = self.existing_outcome(&action, &key)? {
                return Ok(existing);
            }
        }

        let item = Item {
            id: action.item_id.clone(),
            title: action.item_id.clone(),
            ..Item::default()
        };
        let specs = self
            .host
            .call_actions(&action.module, &item, DEFAULT_TIMEOUT)?;
        let spec = specs
            .iter()
            .find(|spec| spec.id == action.action)
            .ok_or_else(|| {
                ModuleError::Invalid(format!(
                    "unknown action `{}` for module `{}`",
                    action.action, action.module
                ))
            })?;

        let idempotent_per = spec.idempotent_per.as_deref();
        if action.idempotency_key.is_none() {
            let scope = idempotency_scope(idempotent_per, self.clock.now_ms());
            let key = idempotency_key(
                &action.module,
                &action.item_id,
                &action.action,
                idempotent_per,
                &scope,
            );
            if let Some(existing) = self.existing_outcome(&action, &key)? {
                return Ok(existing);
            }
            action.idempotency_key = Some(key);
        }

        let payload = action.payload.as_object();
        for field in &spec.fields {
            if !field.required {
                continue;
            }
            let present = payload
                .and_then(|object| object.get(&field.id))
                .is_some_and(|value| match value {
                    Value::String(text) => !text.trim().is_empty(),
                    Value::Number(_) | Value::Bool(_) => true,
                    _ => false,
                });
            if !present {
                return Err(ModuleError::Invalid(format!(
                    "action `{}` requires field `{}`",
                    action.action, field.id
                )));
            }
        }
        let rate_limit_per_min = spec.rate_limit_per_min;

        let module = action.module.clone();
        let item_id = action.item_id.clone();
        let action_id = action.action.clone();
        self.pending.push_back(PendingAction {
            action,
            rate_limit_per_min,
        });
        Ok(QueueOutcome {
            module,
            item_id,
            action: action_id,
            status: ModuleActionStatus::Proposed,
            queued: true,
            audit_id: None,
            result: None,
            error: None,
        })
    }

    /// Rejects a queued action before execution: records it as `skipped` and never calls `perform`.
    pub fn cancel(
        &mut self,
        module: &str,
        item_id: &str,
        action: &str,
    ) -> Result<QueueOutcome, ModuleError> {
        let position = self.pending.iter().position(|pending| {
            pending.action.module == module
                && pending.action.item_id == item_id
                && pending.action.action == action
        });
        let Some(position) = position else {
            return Err(ModuleError::NotFound(format!(
                "no queued action `{action}` for `{module}`/`{item_id}`"
            )));
        };
        let Some(pending) = self.pending.remove(position) else {
            return Err(ModuleError::NotFound(format!(
                "no queued action `{action}` for `{module}`/`{item_id}`"
            )));
        };
        let now_ms = self.last_now_ms.max(self.clock.now_ms());
        let audit_id = self.record_action(
            &pending.action,
            ModuleActionStatus::Skipped,
            Some(json!({"message": "cancelled"})),
            now_ms,
        );
        Ok(QueueOutcome {
            module: pending.action.module,
            item_id: pending.action.item_id,
            action: pending.action.action,
            status: ModuleActionStatus::Skipped,
            queued: false,
            audit_id,
            result: None,
            error: None,
        })
    }

    /// Executes eligible queued actions in strict submit order and returns their outcomes.
    pub fn drain(&mut self, now_ms: u64) -> Vec<QueueOutcome> {
        self.last_now_ms = now_ms;
        let mut outcomes = Vec::new();
        while let Some(head) = self.pending.front() {
            let key = (head.action.module.clone(), head.action.action.clone());
            let rate_limit = head.rate_limit_per_min;
            let allowed = match rate_limit {
                Some(limit) if limit > 0 => {
                    let window = self.windows.entry(key.clone()).or_default();
                    window.retain(|ts| in_rate_window(*ts, now_ms));
                    window.len() < limit as usize
                }
                _ => true,
            };
            if !allowed {
                break;
            }
            let Some(pending) = self.pending.pop_front() else {
                break;
            };
            self.windows.entry(key).or_default().push_back(now_ms);

            match self.host.call_perform(
                &pending.action.module,
                &pending.action.action,
                &pending.action.payload,
                pending.action.dry_run,
                DEFAULT_TIMEOUT,
            ) {
                Ok(result) => {
                    let status = if pending.action.dry_run {
                        ModuleActionStatus::Proposed
                    } else {
                        ModuleActionStatus::Done
                    };
                    let response = serde_json::to_value(&result).ok();
                    let audit_id = self.record_action(&pending.action, status, response, now_ms);
                    if !pending.action.dry_run {
                        if let Some(hook) = &self.write_hook {
                            hook(&pending.action.module);
                        }
                    }
                    outcomes.push(QueueOutcome {
                        module: pending.action.module,
                        item_id: pending.action.item_id,
                        action: pending.action.action,
                        status,
                        queued: false,
                        audit_id,
                        result: Some(result),
                        error: None,
                    });
                }
                Err(error) => {
                    let message = error.to_string();
                    let audit_id = self.record_action(
                        &pending.action,
                        ModuleActionStatus::Failed,
                        Some(json!({"error": message})),
                        now_ms,
                    );
                    outcomes.push(QueueOutcome {
                        module: pending.action.module,
                        item_id: pending.action.item_id,
                        action: pending.action.action,
                        status: ModuleActionStatus::Failed,
                        queued: false,
                        audit_id,
                        result: None,
                        error: Some(message),
                    });
                }
            }
        }
        outcomes
    }

    /// Reports when the head action may run, or `None` when there is no queued action or it is
    /// eligible immediately.
    pub fn next_eligible_ms(&self) -> Option<u64> {
        let head = self.pending.front()?;
        let limit = head.rate_limit_per_min?;
        if limit == 0 {
            return None;
        }
        let key = (head.action.module.clone(), head.action.action.clone());
        let window = self.windows.get(&key)?;
        let now_ms = self.last_now_ms.max(self.clock.now_ms());
        let mut count = 0usize;
        let mut oldest: Option<u64> = None;
        for ts in window {
            if in_rate_window(*ts, now_ms) {
                count += 1;
                oldest = Some(oldest.map_or(*ts, |current| current.min(*ts)));
            }
        }
        if count >= limit as usize {
            oldest.map(|ts| ts.saturating_add(RATE_WINDOW_MS))
        } else {
            None
        }
    }

    /// Number of actions still waiting in the queue.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    fn record_action(
        &self,
        action: &QueuedAction,
        status: ModuleActionStatus,
        response: Option<Value>,
        ts_ms: u64,
    ) -> Option<i64> {
        let record = NewModuleAction {
            module: action.module.clone(),
            item_id: action.item_id.clone(),
            action: action.action.clone(),
            status,
            idempotency_key: action.idempotency_key.clone(),
            request: Some(action.payload.clone()),
            response,
            ts: ts_ms.min(i64::MAX as u64) as i64,
        };
        match crate::lock(&self.store).record_module_action(&record) {
            Ok(id) => Some(id),
            Err(err) => {
                if let Some(logger) = &self.logger {
                    logger(
                        "warn",
                        &format!(
                            "cannot record module action `{}`/`{}`/`{}`: {err}",
                            action.module, action.item_id, action.action
                        ),
                    );
                }
                None
            }
        }
    }
}

/// Scope component for the §9.2 idempotency key.
///
/// `"day"` uses the UTC calendar day (`YYYY-MM-DD`). The queue has no session context for
/// `"session"`, so it uses the same UTC day bucket as a documented approximation. `None`
/// (`once`) uses the constant `"once"` scope so the key stays stable across days.
fn idempotency_scope(idempotent_per: Option<&str>, now_ms: u64) -> String {
    match idempotent_per {
        Some(_) => utc_day(now_ms),
        None => "once".to_owned(),
    }
}

/// Formats the UTC calendar day of `now_ms` as `YYYY-MM-DD`.
fn utc_day(now_ms: u64) -> String {
    let days = (now_ms / 86_400_000) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

fn in_rate_window(ts_ms: u64, now_ms: u64) -> bool {
    i128::from(ts_ms) > i128::from(now_ms) - i128::from(RATE_WINDOW_MS)
}
