//! Module host, cache and queue support.

use std::sync::Arc;

use hive_mod_api::Registry;

pub mod cache;
pub mod host;
pub mod queue;

pub use cache::{CacheLookup, ModuleCache, DEFAULT_TTL_SECS};
pub use host::{EventPublisher, ModuleHost, ModuleInfo, DEFAULT_TIMEOUT};
pub use queue::{
    ActionQueue, LogHook, QueueClock, QueueOutcome, QueuedAction, SystemClock, WriteHook,
};

/// Builds the registry of statically linked v1 modules.
pub fn builtin_registry() -> Arc<Registry> {
    let mut registry = Registry::new();
    registry
        .register(Arc::new(hive_mod_demo::DemoModule::new()))
        .expect("built-in module registration");
    Arc::new(registry)
}
