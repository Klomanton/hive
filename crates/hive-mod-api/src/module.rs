//! Module trait and metadata, see spec §9.1.

use serde::{Deserialize, Serialize};

use crate::action::{ActionResult, ActionSpec, ModuleError};
use crate::item::{FetchResult, Filter, Item, ItemDetail};

/// What a module is able to do. Used by the host to decide which UI parts to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub items: bool,
    pub actions: bool,
    pub refresh: bool,
}

/// Module availability probe result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Ready,
    Unavailable(String),
}

/// Contract implemented by every source module.
///
/// Modules never touch the database directly: caching, auditing and the action queue are host
/// responsibilities.
pub trait Module: Send + Sync {
    fn id(&self) -> &str;
    fn version(&self) -> &str;
    fn display_name(&self) -> &str;
    fn capabilities(&self) -> Capabilities;

    /// Fetches items from the source, applying `filter`.
    fn fetch(&self, filter: &Filter) -> Result<FetchResult, ModuleError>;

    /// Returns details and available actions for an item.
    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError>;

    /// Actions declared for a concrete item.
    fn actions(&self, item: &Item) -> Vec<ActionSpec>;

    /// Performs an action. `dry_run` must never mutate state.
    fn perform(
        &self,
        action: &str,
        payload: &serde_json::Value,
        dry_run: bool,
    ) -> Result<ActionResult, ModuleError>;

    /// Validates and applies the module's own config section (`[modules.<id>]`).
    ///
    /// Takes `&self` because modules live behind `Arc<dyn Module>`; implementations keep
    /// mutable config behind interior mutability.
    fn configure(&self, config: &toml::Value) -> Result<(), ModuleError>;

    /// Availability of the external source with a human-readable reason when unavailable.
    fn health(&self) -> Health;
}
