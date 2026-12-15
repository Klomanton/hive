//! Isolated module host, see spec §9.1, §13 and plan T72.
//!
//! Every module call runs off the daemon task with a hard timeout, and a panic inside a module
//! is turned into a regular module error instead of bringing down the daemon. Failures are
//! published as `modules.state` events.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hive_mod_api::{
    ActionResult, ActionSpec, FetchResult, Filter, Health, Item, ItemDetail, ModuleError, Registry,
};
use hive_store::Store;
use serde_json::Value;

/// Default per-call timeout for module operations, see spec §9.1 and §13.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);

/// Callback used to publish daemon events from the module host.
pub type EventPublisher = Arc<dyn Fn(&str, Value) + Send + Sync>;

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

#[allow(dead_code)]
#[derive(Debug, Default)]
struct ModuleRuntimeState {
    last_error: Option<String>,
}

/// Host around the static module registry.
///
/// The host owns runtime state (health/last error) and isolates all module calls from the daemon
/// event loop. Store access belongs to the cache and action queue, which call modules through
/// this host.
#[allow(dead_code)]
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
        let _ = registry;
        todo!("T72: module host construction and initial state are implemented in T72")
    }

    /// Attaches the event publisher used for `modules.state`.
    pub fn with_publisher(self, publisher: EventPublisher) -> Self {
        let _ = publisher;
        todo!("T72: module host event publishing is implemented in T72")
    }

    /// Attaches the shared store used for persisted module metadata and errors.
    pub fn with_store(self, store: Arc<Mutex<Store>>) -> Self {
        let _ = store;
        todo!("T72: module host store wiring is implemented in T72")
    }

    /// Restricts the host to the configured list of enabled module ids.
    pub fn with_enabled(self, enabled: Vec<String>) -> Self {
        let _ = enabled;
        todo!("T72: module host enabled list is implemented in T72")
    }

    /// True when no modules are registered.
    pub fn is_empty(&self) -> bool {
        todo!("T72: module registry emptiness check is implemented in T72")
    }

    /// Lists registered modules with metadata, enabled flag, health and last error.
    pub fn list(&self) -> Vec<ModuleInfo> {
        todo!("T72: module listing is implemented in T72")
    }

    /// Calls `Module::fetch` with panic recovery and a hard timeout.
    pub fn call_fetch(
        &self,
        module_id: &str,
        filter: &Filter,
        timeout: Duration,
    ) -> Result<FetchResult, ModuleError> {
        todo!("T72: isolated fetch for module `{module_id}` with timeout {timeout:?} and filter {filter:?}")
    }

    /// Calls `Module::describe` with panic recovery and a hard timeout.
    pub fn call_describe(
        &self,
        module_id: &str,
        item_id: &str,
        timeout: Duration,
    ) -> Result<ItemDetail, ModuleError> {
        todo!("T72: isolated describe for module `{module_id}` item `{item_id}` with timeout {timeout:?}")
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
        todo!(
            "T72: isolated actions for module `{module_id}` item `{}` with timeout {timeout:?}; \
             call_actions must validate every ActionSpec with ActionSpec::validate() before \
             returning it to the UI",
            item.id
        )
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
        todo!("T72: isolated perform `{action}` on module `{module_id}` (dry_run={dry_run}, timeout={timeout:?}, payload={payload})")
    }

    /// Calls `Module::configure` (shared access; modules use interior mutability) with panic
    /// recovery and a hard timeout.
    pub fn call_configure(
        &self,
        module_id: &str,
        config: &toml::Value,
        timeout: Duration,
    ) -> Result<(), ModuleError> {
        todo!("T72: isolated configure for module `{module_id}` with timeout {timeout:?} and config {config:?}")
    }
}
