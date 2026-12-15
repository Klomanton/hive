//! Module registry and identifier validation.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::action::ModuleError;
use crate::module::Module;

/// Checks a module id against `[a-z0-9_-]+` (non-empty).
pub fn is_valid_module_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Checks a simplified semantic version: three numeric `major.minor.patch` components.
pub fn is_valid_semver(version: &str) -> bool {
    let mut parts = version.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    let Some(patch) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    [major, minor, patch]
        .into_iter()
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// In-memory registry of statically linked modules keyed by module id.
///
/// Modules are stored as `Arc<dyn Module>`, so all trait methods (including
/// [`Module::configure`]) take shared access and use interior mutability for mutable state.
#[derive(Default)]
pub struct Registry {
    modules: BTreeMap<String, Arc<dyn Module>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a module, rejecting invalid ids/versions and duplicate ids.
    pub fn register(&mut self, module: Arc<dyn Module>) -> Result<(), ModuleError> {
        let id = module.id().to_owned();
        if !is_valid_module_id(&id) {
            return Err(ModuleError::Invalid(format!(
                "invalid module id `{id}`: expected [a-z0-9_-]+"
            )));
        }
        let version = module.version().to_owned();
        if !is_valid_semver(&version) {
            return Err(ModuleError::Invalid(format!(
                "invalid module version `{version}` for `{id}`: expected major.minor.patch"
            )));
        }
        if self.modules.contains_key(&id) {
            return Err(ModuleError::Rejected(format!(
                "module `{id}` is already registered"
            )));
        }
        self.modules.insert(id, module);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Module>> {
        self.modules.get(id).cloned()
    }

    /// Registered module ids in deterministic (sorted) order.
    pub fn ids(&self) -> Vec<String> {
        self.modules.keys().cloned().collect()
    }

    /// Registered modules in deterministic (sorted) order.
    pub fn list(&self) -> Vec<Arc<dyn Module>> {
        self.modules.values().cloned().collect()
    }

    /// Modules selected by the config `[modules] enabled` list, in that order; unknown ids are
    /// skipped.
    pub fn enabled(&self, enabled: &[String]) -> Vec<Arc<dyn Module>> {
        enabled
            .iter()
            .filter_map(|id| self.modules.get(id).cloned())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}

/// Builds a stable idempotency key for a module action, see spec §9.2.
///
/// The key format is `module:item:action:policy:scope`, where `policy` is `day` for
/// `Some("day")`, `session` for `Some("session")`, and `once` for `None`. Colon and percent
/// characters inside components are percent-encoded so that different component tuples never
/// collide.
pub fn idempotency_key(
    module: &str,
    item_id: &str,
    action: &str,
    idempotent_per: Option<&str>,
    scope: &str,
) -> String {
    let policy = match idempotent_per {
        Some("day") => "day",
        Some("session") => "session",
        Some(other) => other,
        None => "once",
    };
    format!(
        "{}:{}:{}:{}:{}",
        escape_component(module),
        escape_component(item_id),
        escape_component(action),
        escape_component(policy),
        escape_component(scope)
    )
}

fn escape_component(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            ':' => escaped.push_str("%3A"),
            '%' => escaped.push_str("%25"),
            other => escaped.push(other),
        }
    }
    escaped
}
