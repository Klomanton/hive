use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hive_daemon::modules::host::ModuleHost;
use hive_daemon::modules::queue::{ActionQueue, QueueClock, QueuedAction};
use hive_mod_api::{
    idempotency_key, ActionResult, ActionSpec, Capabilities, FetchResult, Filter, Health, Item,
    ItemDetail, Module, ModuleError, Registry, SideEffect,
};
use hive_store::{ModuleActionStatus, Store};
use serde_json::{json, Value};

struct RecordingModule {
    id: &'static str,
    rate_limit_per_min: Option<u32>,
    executions: Mutex<Vec<String>>,
    perform_calls: AtomicUsize,
    mutations: AtomicUsize,
}

impl RecordingModule {
    fn new(id: &'static str, rate_limit_per_min: Option<u32>) -> Self {
        Self {
            id,
            rate_limit_per_min,
            executions: Mutex::new(Vec::new()),
            perform_calls: AtomicUsize::new(0),
            mutations: AtomicUsize::new(0),
        }
    }

    fn executions(&self) -> Vec<String> {
        self.executions.lock().expect("executions lock").clone()
    }

    fn perform_calls(&self) -> usize {
        self.perform_calls.load(Ordering::SeqCst)
    }

    fn mutations(&self) -> usize {
        self.mutations.load(Ordering::SeqCst)
    }

    fn spec(&self, id: &str, label: &str) -> ActionSpec {
        ActionSpec {
            id: id.to_owned(),
            label: label.to_owned(),
            side_effect: SideEffect::Write,
            requires_confirmation: true,
            fields: Vec::new(),
            idempotent_per: (id == "day").then(|| "day".to_owned()),
            rate_limit_per_min: if id == "bulk" {
                self.rate_limit_per_min
            } else {
                None
            },
        }
    }
}

impl Module for RecordingModule {
    fn id(&self) -> &str {
        self.id
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn display_name(&self) -> &str {
        "Recording module"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            items: false,
            actions: true,
            refresh: false,
        }
    }

    fn fetch(&self, _filter: &Filter) -> Result<FetchResult, ModuleError> {
        Ok(FetchResult::default())
    }

    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError> {
        Err(ModuleError::NotFound(item_id.to_owned()))
    }

    fn actions(&self, _item: &Item) -> Vec<ActionSpec> {
        vec![
            self.spec("bulk", "Bulk action"),
            self.spec("mutate", "Mutate item"),
            self.spec("fail", "Failing action"),
            self.spec("day", "Daily action"),
        ]
    }

    fn perform(
        &self,
        action: &str,
        payload: &Value,
        dry_run: bool,
    ) -> Result<ActionResult, ModuleError> {
        self.perform_calls.fetch_add(1, Ordering::SeqCst);
        let item_id = payload
            .get("item_id")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();

        if action == "fail" {
            return Err(ModuleError::Failed("boom failure".to_owned()));
        }

        self.executions
            .lock()
            .expect("executions lock")
            .push(item_id.clone());

        if dry_run {
            return Ok(ActionResult {
                message: format!("dry run: {action} on {item_id}"),
                dry_run: true,
                payload_preview: Some(payload.clone()),
            });
        }

        self.mutations.fetch_add(1, Ordering::SeqCst);
        Ok(ActionResult {
            message: format!("{action} on {item_id}"),
            dry_run: false,
            payload_preview: None,
        })
    }

    fn configure(&self, _config: &toml::Value) -> Result<(), ModuleError> {
        Ok(())
    }

    fn health(&self) -> Health {
        Health::Ready
    }
}

struct FakeClock {
    now_ms: AtomicU64,
}

impl FakeClock {
    fn new(now_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(now_ms),
        }
    }

    fn set(&self, now_ms: u64) {
        self.now_ms.store(now_ms, Ordering::SeqCst);
    }
}

impl QueueClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

fn setup(
    rate_limit_per_min: Option<u32>,
) -> (
    Arc<Mutex<Store>>,
    Arc<RecordingModule>,
    Arc<ModuleHost>,
    Arc<FakeClock>,
) {
    let store = Arc::new(Mutex::new(
        Store::open_in_memory().expect("in-memory store"),
    ));
    let module = Arc::new(RecordingModule::new("recorder", rate_limit_per_min));
    let mut registry = Registry::new();
    registry
        .register(module.clone())
        .expect("register recording module");
    let host = Arc::new(ModuleHost::new(Arc::new(registry)));
    let clock = Arc::new(FakeClock::new(0));
    (store, module, host, clock)
}

fn audit_rows(store: &Arc<Mutex<Store>>, module: &str) -> Vec<hive_store::StoredModuleAction> {
    store
        .lock()
        .expect("store lock")
        .module_actions(Some(module))
        .expect("module actions")
}

fn action(item_id: &str, action: &str, dry_run: bool) -> QueuedAction {
    QueuedAction::new(
        "recorder",
        item_id,
        action,
        json!({"item_id": item_id}),
        dry_run,
    )
}

#[test]
fn rate_limit_pauses_after_sixty_actions_until_next_minute() {
    let (store, module, host, clock) = setup(Some(60));
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock.clone());

    for index in 0..70 {
        let item_id = format!("item-{index}");
        queue
            .submit(action(&item_id, "bulk", false))
            .expect("submit bulk action");
    }
    assert_eq!(queue.pending_len(), 70);

    queue.drain(0);
    assert_eq!(queue.pending_len(), 10);
    assert_eq!(module.executions().len(), 60);
    assert_eq!(queue.next_eligible_ms(), Some(60_000));

    clock.set(60_001);
    queue.drain(60_001);
    assert_eq!(queue.pending_len(), 0);
    assert_eq!(queue.next_eligible_ms(), None);
    assert_eq!(module.executions().len(), 70);
}

#[test]
fn rejected_action_is_skipped_and_never_calls_perform() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);

    queue
        .submit(action("item-1", "mutate", false))
        .expect("submit action");
    assert_eq!(queue.pending_len(), 1);

    let outcome = queue
        .cancel("recorder", "item-1", "mutate")
        .expect("cancel action");
    assert_eq!(outcome.status, ModuleActionStatus::Skipped);
    assert!(!outcome.queued);
    assert_eq!(queue.pending_len(), 0);

    queue.drain(0);
    assert_eq!(module.perform_calls(), 0);
    assert_eq!(module.mutations(), 0);
    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, ModuleActionStatus::Skipped);
}

#[test]
fn dry_run_never_records_done_and_does_not_mutate_module_state() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);

    queue
        .submit(action("item-1", "mutate", true))
        .expect("submit dry run");
    let outcomes = queue.drain(0);
    assert_eq!(outcomes.len(), 1);
    assert_ne!(outcomes[0].status, ModuleActionStatus::Done);
    assert!(
        matches!(
            outcomes[0].status,
            ModuleActionStatus::Proposed | ModuleActionStatus::Skipped
        ),
        "unexpected dry-run status: {:?}",
        outcomes[0].status
    );
    assert_eq!(
        outcomes[0].result.as_ref().map(|result| result.dry_run),
        Some(true)
    );
    assert_eq!(module.mutations(), 0, "dry run must not mutate state");

    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].status, ModuleActionStatus::Done);
}

#[test]
fn failed_perform_records_failed_with_reason() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);

    queue
        .submit(action("item-1", "fail", false))
        .expect("submit failing action");
    let outcomes = queue.drain(0);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].status, ModuleActionStatus::Failed);
    assert!(
        outcomes[0]
            .error
            .as_deref()
            .is_some_and(|message| message.contains("boom failure")),
        "unexpected failure outcome: {:?}",
        outcomes[0]
    );
    assert_eq!(module.perform_calls(), 1);
    assert_eq!(module.mutations(), 0);

    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, ModuleActionStatus::Failed);
    let response = rows[0]
        .response
        .as_ref()
        .map(Value::to_string)
        .unwrap_or_default();
    assert!(
        response.contains("boom failure"),
        "failed audit row must carry the reason: {response}"
    );
}

#[test]
fn duplicate_idempotency_key_does_not_call_perform_twice() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);
    let key = idempotency_key("recorder", "item-1", "mutate", None, "scope-1");
    let queued = action("item-1", "mutate", false).with_idempotency_key(key);

    queue.submit(queued.clone()).expect("first submit");
    let first = queue.drain(0);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].status, ModuleActionStatus::Done);
    assert_eq!(module.perform_calls(), 1);
    assert_eq!(audit_rows(&store, "recorder").len(), 1);

    let repeated = queue.submit(queued).expect("duplicate submit");
    assert_eq!(repeated.status, ModuleActionStatus::Done);
    assert!(!repeated.queued);
    assert_eq!(
        repeated
            .result
            .as_ref()
            .map(|result| result.message.as_str()),
        Some("mutate on item-1")
    );
    queue.drain(0);
    assert_eq!(
        module.perform_calls(),
        1,
        "duplicate key must not call perform again"
    );
    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, ModuleActionStatus::Done);
}

#[test]
fn actions_execute_in_submit_order() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);

    for index in 0..5 {
        let item_id = format!("item-{index}");
        queue
            .submit(action(&item_id, "mutate", false))
            .expect("submit ordered action");
    }
    let outcomes = queue.drain(0);
    assert_eq!(outcomes.len(), 5);
    assert_eq!(
        module.executions(),
        vec![
            "item-0".to_owned(),
            "item-1".to_owned(),
            "item-2".to_owned(),
            "item-3".to_owned(),
            "item-4".to_owned(),
        ]
    );
    assert_eq!(module.mutations(), 5);
}

#[test]
fn duplicate_pending_key_is_enqueued_once_before_drain() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock);
    let key = idempotency_key("recorder", "item-1", "mutate", None, "scope-1");
    let queued = action("item-1", "mutate", false).with_idempotency_key(key);

    queue.submit(queued.clone()).expect("first submit");
    let duplicate = queue.submit(queued).expect("duplicate submit before drain");
    assert_eq!(duplicate.status, ModuleActionStatus::Proposed);
    assert!(duplicate.queued);
    assert_eq!(
        queue.pending_len(),
        1,
        "duplicate key must not enqueue twice"
    );

    let outcomes = queue.drain(0);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].status, ModuleActionStatus::Done);
    assert_eq!(module.perform_calls(), 1);
    assert_eq!(audit_rows(&store, "recorder").len(), 1);
}

#[test]
fn derived_day_key_dedupes_same_day_and_rolls_over_next_day() {
    let (store, module, host, clock) = setup(None);
    let mut queue = ActionQueue::new(Arc::clone(&store), host, clock.clone());

    let first = action("item-1", "day", false);
    queue.submit(first.clone()).expect("first day submit");
    let duplicate = queue
        .submit(first)
        .expect("duplicate same-day submit before drain");
    assert_eq!(duplicate.status, ModuleActionStatus::Proposed);
    assert!(duplicate.queued);
    assert_eq!(queue.pending_len(), 1);

    let outcomes = queue.drain(0);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].status, ModuleActionStatus::Done);
    assert_eq!(module.perform_calls(), 1);
    let day_one_key = idempotency_key("recorder", "item-1", "day", Some("day"), "1970-01-01");
    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].idempotency_key.as_deref(),
        Some(day_one_key.as_str())
    );

    // A new UTC day gets a distinct key and is allowed to run again.
    let next_day_ms = 86_400_000;
    clock.set(next_day_ms);
    queue
        .submit(action("item-1", "day", false))
        .expect("next-day submit");
    let next = queue.drain(next_day_ms);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].status, ModuleActionStatus::Done);
    assert_eq!(module.perform_calls(), 2);

    let day_two_key = idempotency_key("recorder", "item-1", "day", Some("day"), "1970-01-02");
    let rows = audit_rows(&store, "recorder");
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .any(|row| row.idempotency_key.as_deref() == Some(day_one_key.as_str())));
    assert!(rows
        .iter()
        .any(|row| row.idempotency_key.as_deref() == Some(day_two_key.as_str())));
}
