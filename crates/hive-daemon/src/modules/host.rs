//! Isolated module host, see spec §9.1, §13 and plan T72.
//!
//! Every module call runs off the daemon task with a hard timeout, and a panic inside a module
//! is turned into a regular module error instead of bringing down the daemon. Failures are
//! published as `modules.state` events.

use std::any::Any;
use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use hive_mod_api::{
    ActionResult, ActionSpec, FetchResult, Filter, Health, Item, ItemDetail, Module, ModuleError,
    Registry,
};
use hive_store::{ModuleRecord, Store};
use serde_json::{json, Value};

/// Default per-call timeout for module operations, see spec §9.1 and §13.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);

/// Callback used to publish daemon events from the module host.
pub type EventPublisher = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Event name published when a module's runtime state changes.
const MODULES_STATE_EVENT: &str = "modules.state";

/// Metadata and current health of one registered module, see `modules.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInfo {
    pub id: String,
    pub version: String,
    pub display_name: String,
    pub enabled: bool,
    pub health: Health,
    pub last_error: Option<String>,
}

#[derive(Debug, Default)]
struct ModuleRuntimeState {
    last_error: Option<String>,
}

/// Host around the static module registry.
///
/// The host owns runtime state (health/last error) and isolates all module calls from the daemon
/// event loop. Store access belongs to the cache and action queue, which call modules through
/// this host.
pub struct ModuleHost {
    registry: Arc<Registry>,
    state: Mutex<HashMap<String, ModuleRuntimeState>>,
    publisher: Option<EventPublisher>,
    enabled: Vec<String>,
    store: Option<Arc<Mutex<Store>>>,
}

impl ModuleHost {
    /// Builds a host with all registered modules enabled.
    pub fn new(registry: Arc<Registry>) -> Self {
        let enabled = registry.ids();
        Self {
            registry,
            state: Mutex::new(HashMap::new()),
            publisher: None,
            enabled,
            store: None,
        }
    }

    /// Attaches the event publisher used for `modules.state`.
    pub fn with_publisher(mut self, publisher: EventPublisher) -> Self {
        self.publisher = Some(publisher);
        self
    }

    /// Attaches the shared store used for persisted module metadata and errors.
    pub fn with_store(mut self, store: Arc<Mutex<Store>>) -> Self {
        self.store = Some(store);
        self.sync_store_metadata();
        self
    }

    /// Restricts the host to the configured list of enabled module ids.
    pub fn with_enabled(mut self, enabled: Vec<String>) -> Self {
        self.enabled = enabled;
        self.sync_store_enabled();
        self
    }

    /// True when no modules are registered.
    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }

    /// Lists registered modules with metadata, enabled flag, health and last error.
    ///
    /// Disabled modules are not probed (an external module process would be started lazily by
    /// its health check), and the health probe runs before reading version/display name so the
    /// first `modules.list` reports the metadata from the module handshake.
    pub fn list(&self) -> Vec<ModuleInfo> {
        self.registry
            .list()
            .into_iter()
            .map(|module| {
                let id = module.id().to_owned();
                let enabled = self.enabled.iter().any(|enabled| enabled == &id);
                let last_error = crate::lock(&self.state)
                    .get(&id)
                    .and_then(|state| state.last_error.clone());
                let health = if enabled {
                    safe_health(Arc::clone(&module))
                } else {
                    Health::Unavailable(format!("module `{id}` is disabled"))
                };
                ModuleInfo {
                    enabled,
                    version: module.version().to_owned(),
                    display_name: module.display_name().to_owned(),
                    health,
                    id,
                    last_error,
                }
            })
            .collect()
    }

    /// Calls `Module::fetch` with panic recovery and a hard timeout.
    pub fn call_fetch(
        &self,
        module_id: &str,
        filter: &Filter,
        timeout: Duration,
    ) -> Result<FetchResult, ModuleError> {
        let module = self.resolve(module_id)?;
        let filter = filter.clone();
        self.run_call(module_id, timeout, move || module.fetch(&filter))
    }

    /// Calls `Module::describe` with panic recovery and a hard timeout.
    pub fn call_describe(
        &self,
        module_id: &str,
        item_id: &str,
        timeout: Duration,
    ) -> Result<ItemDetail, ModuleError> {
        let module = self.resolve(module_id)?;
        let item_id = item_id.to_owned();
        self.run_call(module_id, timeout, move || module.describe(&item_id))
    }

    /// Calls `Module::actions` with panic recovery and a hard timeout.
    ///
    /// Every returned spec must satisfy [`ActionSpec::validate`] before it is returned to the UI
    /// (write actions require confirmation, non-empty ids and labels, unique non-empty field ids).
    pub fn call_actions(
        &self,
        module_id: &str,
        item: &Item,
        timeout: Duration,
    ) -> Result<Vec<ActionSpec>, ModuleError> {
        let module = self.resolve(module_id)?;
        let item = item.clone();
        self.run_call(module_id, timeout, move || {
            let specs = module.actions(&item);
            for spec in &specs {
                spec.validate()?;
            }
            Ok(specs)
        })
    }

    /// Calls `Module::perform` with panic recovery and a hard timeout.
    pub fn call_perform(
        &self,
        module_id: &str,
        action: &str,
        payload: &Value,
        dry_run: bool,
        timeout: Duration,
    ) -> Result<ActionResult, ModuleError> {
        let module = self.resolve(module_id)?;
        let action = action.to_owned();
        let payload = payload.clone();
        self.run_call(module_id, timeout, move || {
            module.perform(&action, &payload, dry_run)
        })
    }

    /// Calls `Module::configure` (shared access; modules use interior mutability) with panic
    /// recovery and a hard timeout.
    pub fn call_configure(
        &self,
        module_id: &str,
        config: &toml::Value,
        timeout: Duration,
    ) -> Result<(), ModuleError> {
        let module = self.resolve(module_id)?;
        let config = config.clone();
        self.run_call(module_id, timeout, move || module.configure(&config))
    }

    fn resolve(&self, module_id: &str) -> Result<Arc<dyn Module>, ModuleError> {
        let module = self
            .registry
            .get(module_id)
            .ok_or_else(|| ModuleError::NotFound(format!("module `{module_id}` not found")))?;
        if !self.enabled.iter().any(|enabled| enabled == module_id) {
            return Err(ModuleError::Unavailable(format!(
                "module `{module_id}` is disabled"
            )));
        }
        Ok(module)
    }

    fn run_call<T, F>(&self, module_id: &str, timeout: Duration, call: F) -> Result<T, ModuleError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, ModuleError> + Send + 'static,
    {
        let result = self.run_isolated(module_id, timeout, call);
        match &result {
            Ok(_) => self.record_success(module_id),
            Err(error) => self.record_failure(module_id, error),
        }
        result
    }

    fn run_isolated<T, F>(
        &self,
        module_id: &str,
        timeout: Duration,
        call: F,
    ) -> Result<T, ModuleError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, ModuleError> + Send + 'static,
    {
        let deadline = Instant::now() + timeout;
        let module_for_panic = module_id.to_owned();
        let (sender, receiver) = mpsc::channel();
        let spawn_result = std::thread::Builder::new()
            .name(format!("hive-mod-{module_id}"))
            .spawn(move || {
                let outcome =
                    panic::catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|payload| {
                        Err(ModuleError::Failed(format!(
                            "module `{module_for_panic}` panicked: {}",
                            panic_message(payload.as_ref())
                        )))
                    });
                let _ = sender.send(outcome);
            });
        if let Err(err) = spawn_result {
            return Err(ModuleError::Failed(format!(
                "cannot start module `{module_id}` worker: {err}"
            )));
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(ModuleError::Unavailable(format!(
                "module `{module_id}` timed out after {timeout:?}"
            ))),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ModuleError::Failed(format!(
                "module `{module_id}` worker stopped without a result"
            ))),
        }
    }

    fn record_failure(&self, module_id: &str, error: &ModuleError) {
        let message = error.to_string();
        crate::lock(&self.state)
            .entry(module_id.to_owned())
            .or_default()
            .last_error = Some(message.clone());

        if let Some(store) = &self.store {
            let store = crate::lock(store);
            let _ = store.set_module_last_error(module_id, Some(&message));
        }

        if let Some(publisher) = &self.publisher {
            let data = json!({
                "module": module_id,
                "module_id": module_id,
                "id": module_id,
                "health": {
                    "Unavailable": message.clone(),
                },
                "last_error": message.clone(),
                "error": message,
            });
            publisher(MODULES_STATE_EVENT, data);
        }
    }

    fn record_success(&self, module_id: &str) {
        let previous = {
            let mut state = crate::lock(&self.state);
            state
                .entry(module_id.to_owned())
                .or_default()
                .last_error
                .take()
        };
        if previous.is_none() {
            return;
        }

        if let Some(store) = &self.store {
            let store = crate::lock(store);
            let _ = store.set_module_last_error(module_id, None);
        }

        if let Some(publisher) = &self.publisher {
            let data = json!({
                "module": module_id,
                "module_id": module_id,
                "id": module_id,
                "health": "Ready",
                "last_error": Value::Null,
                "error": Value::Null,
            });
            publisher(MODULES_STATE_EVENT, data);
        }
    }

    fn sync_store_metadata(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let store = crate::lock(store);
        let existing = store.modules().unwrap_or_default();
        let existing: HashMap<String, ModuleRecord> = existing
            .into_iter()
            .map(|record| (record.id.clone(), record))
            .collect();
        let mut state = crate::lock(&self.state);
        for module in self.registry.list() {
            let id = module.id().to_owned();
            let current = existing.get(&id);
            let stored_error = current.and_then(|record| record.last_error.clone());
            let runtime_error = state
                .get(&id)
                .and_then(|runtime| runtime.last_error.clone());
            if runtime_error.is_none() {
                if let Some(error) = stored_error.clone() {
                    state.entry(id.clone()).or_default().last_error = Some(error);
                }
            }
            let last_error = runtime_error.or(stored_error);
            let record = ModuleRecord {
                version: Some(module.version().to_owned()),
                enabled: self.enabled.iter().any(|enabled| enabled == &id),
                config: current.and_then(|record| record.config.clone()),
                last_error,
                id,
            };
            let _ = store.upsert_module(&record);
        }
    }

    fn sync_store_enabled(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let store = crate::lock(store);
        for module in self.registry.list() {
            let id = module.id();
            let enabled = self.enabled.iter().any(|candidate| candidate == id);
            let _ = store.set_module_enabled(id, enabled);
        }
    }
}

fn safe_health(module: Arc<dyn Module>) -> Health {
    let (sender, receiver) = mpsc::channel();
    let spawn_result = std::thread::Builder::new()
        .name(format!("hive-mod-health-{}", module.id()))
        .spawn(move || {
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| module.health())).unwrap_or_else(
                |payload| {
                    Health::Unavailable(format!(
                        "module panicked during health check: {}",
                        panic_message(payload.as_ref())
                    ))
                },
            );
            let _ = sender.send(outcome);
        });
    if let Err(err) = spawn_result {
        return Health::Unavailable(format!("cannot start health check: {err}"));
    }
    match receiver.recv_timeout(DEFAULT_TIMEOUT) {
        Ok(health) => health,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Health::Unavailable("module health check timed out".to_owned())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Health::Unavailable("module health check stopped without a result".to_owned())
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}
