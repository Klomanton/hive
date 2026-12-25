//! Store-backed cache of module items, see spec §9.1, §14 and plan T72.
//!
//! A successful refresh replaces the `module_items` snapshot for one module. On a failed fetch
//! the last snapshot is returned instead, flagged as stale, so the source tab degrades to cached
//! data while the rest of the daemon keeps working.

use std::sync::{Arc, Mutex};

use hive_mod_api::{Filter, Item, ModuleError};
use hive_store::Store;

use crate::modules::host::{ModuleHost, DEFAULT_TIMEOUT};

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
pub struct ModuleCache {
    store: Arc<Mutex<Store>>,
    ttl_secs: i64,
}

impl ModuleCache {
    /// Builds a cache with the default TTL ([`DEFAULT_TTL_SECS`]).
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        Self::with_ttl_secs(store, DEFAULT_TTL_SECS)
    }

    /// Builds a cache with an explicit TTL in seconds.
    pub fn with_ttl_secs(store: Arc<Mutex<Store>>, ttl_secs: i64) -> Self {
        Self { store, ttl_secs }
    }

    /// Fetches the full module list through the host and replaces the stored snapshot for
    /// `module_id`. The returned items are filtered by `filter` on read; the stored snapshot
    /// stays unfiltered so later reads with another filter do not poison the cache.
    pub fn refresh(
        &self,
        host: &ModuleHost,
        module_id: &str,
        filter: &Filter,
        now: i64,
    ) -> Result<Vec<Item>, ModuleError> {
        let fetched = host.call_fetch(module_id, &Filter::default(), DEFAULT_TIMEOUT)?;
        let rows = fetched
            .items
            .iter()
            .map(|item| {
                serde_json::to_value(item)
                    .map(|payload| (item.id.clone(), payload))
                    .map_err(|err| {
                        ModuleError::Failed(format!(
                            "cannot serialize item `{}` of module `{module_id}`: {err}",
                            item.id
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        crate::lock(&self.store)
            .replace_module_items(module_id, &rows, now)
            .map_err(|err| {
                ModuleError::Failed(format!(
                    "cannot store cached items for module `{module_id}`: {err}"
                ))
            })?;
        Ok(filter_items(fetched.items, filter))
    }

    /// Drops the stored snapshot for `module_id` so the next read fetches fresh items.
    pub fn invalidate(&self, module_id: &str) -> Result<(), ModuleError> {
        crate::lock(&self.store)
            .clear_module_items(module_id)
            .map_err(|err| {
                ModuleError::Failed(format!(
                    "cannot invalidate cached items for module `{module_id}`: {err}"
                ))
            })
    }

    /// Returns the stored snapshot for `module_id`.
    pub fn items(&self, module_id: &str) -> Result<Vec<Item>, ModuleError> {
        let rows = crate::lock(&self.store)
            .module_items(module_id)
            .map_err(|err| {
                ModuleError::Failed(format!(
                    "cannot read cached items for module `{module_id}`: {err}"
                ))
            })?;
        rows.into_iter()
            .map(|(item_id, payload)| {
                serde_json::from_value(payload).map_err(|err| {
                    ModuleError::Failed(format!(
                        "cannot decode cached item `{item_id}` of module `{module_id}`: {err}"
                    ))
                })
            })
            .collect()
    }

    /// Returns the stored snapshot for `module_id` filtered on read.
    pub fn items_filtered(
        &self,
        module_id: &str,
        filter: &Filter,
    ) -> Result<Vec<Item>, ModuleError> {
        Ok(filter_items(self.items(module_id)?, filter))
    }

    fn fetched_at(&self, module_id: &str) -> Result<Option<i64>, ModuleError> {
        crate::lock(&self.store)
            .module_items_fetched_at(module_id)
            .map_err(|err| {
                ModuleError::Failed(format!(
                    "cannot read cache timestamp for module `{module_id}`: {err}"
                ))
            })
    }

    /// Forces a refresh and falls back to the filtered stored snapshot when the fetch fails.
    ///
    /// Unknown modules without a stored snapshot stay errors.
    pub fn refresh_or_stale(
        &self,
        host: &ModuleHost,
        module_id: &str,
        filter: &Filter,
        now: i64,
    ) -> Result<CacheLookup, ModuleError> {
        match self.refresh(host, module_id, filter, now) {
            Ok(items) => Ok(CacheLookup {
                items,
                from_cache: false,
                stale: false,
                error: None,
            }),
            Err(error) => {
                if self.fetched_at(module_id)?.is_some() {
                    Ok(CacheLookup {
                        items: self.items_filtered(module_id, filter)?,
                        from_cache: true,
                        stale: true,
                        error: Some(error),
                    })
                } else {
                    Err(error)
                }
            }
        }
    }

    /// Returns fresh cached items when age <= TTL, otherwise refreshes.
    ///
    /// When a refresh fails but a stored snapshot exists, the filtered snapshot is returned with
    /// `stale = true` and the fetch error attached. Unknown modules with no snapshot are errors.
    pub fn items_or_fetch(
        &self,
        host: &ModuleHost,
        module_id: &str,
        filter: &Filter,
        now: i64,
    ) -> Result<CacheLookup, ModuleError> {
        let fetched_at = self.fetched_at(module_id)?;
        if let Some(fetched_at) = fetched_at {
            if now.saturating_sub(fetched_at) <= self.ttl_secs {
                return Ok(CacheLookup {
                    items: self.items_filtered(module_id, filter)?,
                    from_cache: true,
                    stale: false,
                    error: None,
                });
            }
        }
        self.refresh_or_stale(host, module_id, filter, now)
    }
}

/// Applies `hive_mod_api::Filter` semantics to an item snapshot on read.
fn filter_items(items: Vec<Item>, filter: &Filter) -> Vec<Item> {
    let query = filter.query.as_deref().map(str::to_lowercase);
    let group = filter.group.as_deref().map(str::to_lowercase);
    items
        .into_iter()
        .filter(|item| {
            if let Some(query) = &query {
                let title_matches = item.title.to_lowercase().contains(query);
                let id_matches = item.id.to_lowercase().contains(query);
                if !(title_matches || id_matches) {
                    return false;
                }
            }
            if let Some(group) = &group {
                let Some(subtitle) = &item.subtitle else {
                    return false;
                };
                if !subtitle.to_lowercase().contains(group) {
                    return false;
                }
            }
            true
        })
        .collect()
}
