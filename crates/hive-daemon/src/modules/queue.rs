//! Sequential module action queue with rate limiting and audit, see spec §9.2 and plan T74.
//!
//! Actions run strictly in submit order, one at a time. A sliding one-minute window per
//! `(module, action)` honours `ActionSpec::rate_limit_per_min`; when the window is full the
//! action stays queued until `next_eligible_ms`. Every attempt is recorded in `module_actions`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use hive_mod_api::{ActionResult, ModuleError};
use hive_store::{ModuleActionStatus, Store};
use serde_json::Value;

use crate::modules::host::ModuleHost;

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

#[allow(dead_code)]
struct PendingAction {
    action: QueuedAction,
    rate_limit_per_min: Option<u32>,
}

/// Sequential action queue backed by the store audit table.
///
/// `submit` resolves `rate_limit_per_min` from the module's `ActionSpec` via the host and
/// enqueues the action; `drain` executes eligible actions in order. Re-submitting an action whose
/// idempotency key is already `done` returns the existing result without calling `perform`.
#[allow(dead_code)]
pub struct ActionQueue {
    store: Arc<Mutex<Store>>,
    host: Arc<ModuleHost>,
    clock: Arc<dyn QueueClock>,
    pending: VecDeque<PendingAction>,
    windows: HashMap<(String, String), VecDeque<u64>>,
    last_now_ms: u64,
}

impl ActionQueue {
    /// Builds a queue over the shared store, the module host and a clock.
    pub fn new(
        store: Arc<Mutex<Store>>,
        host: Arc<ModuleHost>,
        clock: Arc<dyn QueueClock>,
    ) -> Self {
        let _ = (store, host, clock);
        todo!("T74: action queue construction is implemented in T74")
    }

    /// Enqueues one action, or returns the existing result for an already `done` idempotency key.
    pub fn submit(&mut self, action: QueuedAction) -> Result<QueueOutcome, ModuleError> {
        todo!("T74: queue submission for `{action:?}` is implemented in T74")
    }

    /// Rejects a queued action before execution: records it as `skipped` and never calls `perform`.
    pub fn cancel(
        &mut self,
        module: &str,
        item_id: &str,
        action: &str,
    ) -> Result<QueueOutcome, ModuleError> {
        todo!(
            "T74: cancelling queued action `{module}`/`{item_id}`/`{action}` is implemented in T74"
        )
    }

    /// Executes eligible queued actions in strict submit order and returns their outcomes.
    pub fn drain(&mut self, now_ms: u64) -> Vec<QueueOutcome> {
        todo!("T74: draining the action queue at {now_ms} is implemented in T74")
    }

    /// Reports when the head action may run, or `None` when there is no queued action or it is
    /// eligible immediately.
    pub fn next_eligible_ms(&self) -> Option<u64> {
        todo!("T74: next eligible queue timestamp is implemented in T74")
    }

    /// Number of actions still waiting in the queue.
    pub fn pending_len(&self) -> usize {
        todo!("T74: pending queue length is implemented in T74")
    }
}
