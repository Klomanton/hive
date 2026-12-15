//! Store-backed cache of module items, see spec §9.1, §14 and plan T72.
//!
//! A successful refresh replaces the `module_items` snapshot for one module. On a failed fetch
//! the last snapshot is returned instead, flagged as stale, so the source tab degrades to cached
//! data while the rest of the daemon keeps working.

use std::sync::{Arc, Mutex};

use hive_mod_api::{Filter, Item, ModuleError};
use hive_store::Store;

use crate::modules::host::ModuleHost;

/// Default cache lifetime in seconds, see spec §14 and plan T72.
pub const DEFAULT_TTL_SECS: i64 = 60;

/// Result of `items_or_fetch`: items plus freshness and degradation flags.
#[derive(Debug, Clone, PartialEq)]
pub struct CacheLookup {
    pub items: Vec<Item>,
    /// True when the items came from the stored snapshot without a fetch.
    pub from_cache: bool,
    /// True when a refresh failed and the stored snapshot was served instead.
    pub stale: bool,
    /// Fetch error kept alongside a stale snapshot, see spec §14.
    pub error: Option<ModuleError>,
}

/// Cache of module items backed by the `module_items` store table.
#[allow(dead_code)]
pub struct ModuleCache {
    store: Arc<Mutex<Store>>,
    ttl_secs: i64,
}

impl ModuleCache {
    /// Builds a cache with the default TTL ([`DEFAULT_TTL_SECS`]).
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        let _ = store;
        todo!("T72: module cache construction is implemented in T72")
    }

    /// Builds a cache with an explicit TTL in seconds.
    pub fn with_ttl_secs(store: Arc<Mutex<Store>>, ttl_secs: i64) -> Self {
        let _ = (store, ttl_secs);
        todo!("T72: module cache construction with TTL is implemented in T72")
    }

    /// Fetches through the host and replaces the stored snapshot for `module_id`.
    pub fn refresh(
        &self,
        host: &ModuleHost,
        module_id: &str,
        filter: &Filter,
        now: i64,
    ) -> Result<Vec<Item>, ModuleError> {
        let _ = host;
        todo!("T72: module cache refresh for `{module_id}` at {now} with filter {filter:?}")
    }

    /// Returns the stored snapshot for `module_id`.
    pub fn items(&self, module_id: &str) -> Result<Vec<Item>, ModuleError> {
        todo!("T72: cached module items read for `{module_id}` is implemented in T72")
    }

    /// Returns fresh cached items when age <= TTL, otherwise refreshes.
    ///
    /// When a refresh fails but a stored snapshot exists, the snapshot is returned with
    /// `stale = true` and the fetch error attached. Unknown modules with no snapshot are errors.
    pub fn items_or_fetch(
        &self,
        host: &ModuleHost,
        module_id: &str,
        filter: &Filter,
        now: i64,
    ) -> Result<CacheLookup, ModuleError> {
        let _ = host;
        todo!("T72: module cache lookup for `{module_id}` at {now} with filter {filter:?}")
    }
}
