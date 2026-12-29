//! Module host, cache and queue support.

use std::sync::Arc;

use hive_mod_api::Registry;

pub mod cache;
pub mod external;
pub mod host;
pub mod queue;

pub use cache::{CacheLookup, ModuleCache, DEFAULT_TTL_SECS};
pub use external::{ExternalModule, EXTERNAL_API_VERSION};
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

/// Builds the module registry from the daemon config: the built-in demo module plus one
/// [`ExternalModule`] per `[modules.external.<id>]` entry.
///
/// Registration problems for external modules are returned as warnings instead of aborting
/// startup, so one bad section cannot take down the daemon.
pub fn registry_from_config(config: &hive_core::Config) -> (Arc<Registry>, Vec<String>) {
    let mut registry = Registry::new();
    registry
        .register(Arc::new(hive_mod_demo::DemoModule::new()))
        .expect("built-in module registration");
    let mut warnings = Vec::new();
    for (id, external) in &config.modules.external {
        let module = ExternalModule::new(id.clone(), external.clone());
        if let Err(err) = registry.register(Arc::new(module)) {
            warnings.push(format!("cannot register external module `{id}`: {err}"));
        }
    }
    (Arc::new(registry), warnings)
}
