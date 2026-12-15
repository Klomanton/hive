//! Universal source-module tab view model (T73, spec §9.1–9.3, §12).
//!
//! Every configured module gets its own [`ModuleTab`]. Tabs are independent: an error, timeout
//! or panic of one module only marks that tab as failed while sessions and other tabs keep
//! working. Items keep the order returned by the module — [`ModuleTab::groups`] groups them by
//! `subtitle` (project/board/column) without reordering, and [`ModuleTab::items`] applies the
//! tab filters.

use std::collections::HashMap;

use hive_mod_api::{ActionSpec, Item, Module};

/// Loading state of a source-module tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleTabState {
    /// Items are being fetched.
    Loading,
    /// Items were fetched successfully.
    Ready(Vec<Item>),
    /// The module failed, timed out or returned an error; the string is the human-readable reason.
    Error(String),
    /// The module is disabled in configuration or no modules are registered.
    Disabled,
}

/// One item row prepared for display in a module tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub state: Option<String>,
    pub labels: Vec<String>,
    pub url: Option<String>,
    /// True when the module truncated the group this item belongs to (spec §9.1).
    pub truncated_group: bool,
    /// Actions available on this item as declared by the module.
    pub actions: Vec<ActionSpec>,
}

/// A group of rows sharing the same `subtitle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemGroup {
    pub subtitle: Option<String>,
    pub items: Vec<ItemRow>,
}

/// View model of one source-module tab.
///
/// Filters are applied in [`ModuleTab::items`] and [`ModuleTab::groups`]:
/// - `query`: case-insensitive substring of `title` or `id`;
/// - `state_filter`: case-insensitive exact match of `state`;
/// - `label_filter`: case-insensitive exact match of one of `labels`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleTab {
    pub module_id: String,
    pub display_name: String,
    pub state: ModuleTabState,
    pub query: Option<String>,
    pub state_filter: Option<String>,
    pub label_filter: Option<String>,
    #[allow(dead_code)]
    actions: HashMap<String, Vec<ActionSpec>>,
}

impl ModuleTab {
    /// Creates a tab in [`ModuleTabState::Loading`] with no filters and no actions.
    pub fn new(_module_id: impl Into<String>, _display_name: impl Into<String>) -> Self {
        todo!("T73: create a module tab in Loading state")
    }

    /// Replaces the tab state with [`ModuleTabState::Ready`] and the fetched items.
    pub fn set_items(&mut self, _items: Vec<Item>) {
        todo!("T73: store fetched items and mark the tab Ready")
    }

    /// Marks the tab as failed with a human-readable reason; other tabs are unaffected.
    pub fn set_error(&mut self, _reason: impl Into<String>) {
        todo!("T73: mark this tab as Error with the module failure reason")
    }

    /// Marks the tab as disabled (module disabled in config or empty registry).
    pub fn set_disabled(&mut self) {
        todo!("T73: mark this tab as Disabled")
    }

    /// Collects per-item action specs for all current items via [`Module::actions`].
    pub fn set_actions(&mut self, _module: &dyn Module) {
        todo!("T73: resolve per-item action specs from Module::actions")
    }

    /// Sets action specs for one item directly (for tests and cached describes).
    pub fn set_item_actions(&mut self, _item_id: impl Into<String>, _actions: Vec<ActionSpec>) {
        todo!("T73: attach action specs to one item row")
    }

    /// Rows after applying the tab filters, preserving item order.
    pub fn items(&self) -> Vec<ItemRow> {
        todo!("T73: filter items by query, state_filter and label_filter")
    }

    /// Rows grouped by `subtitle`, preserving the order of first appearance and item order
    /// within each group. Filters are applied before grouping.
    pub fn groups(&self) -> Vec<ItemGroup> {
        todo!("T73: group filtered rows by subtitle preserving order")
    }

    /// True when any loaded item belongs to a truncated group (`truncated_group`).
    pub fn has_truncated_marker(&self) -> bool {
        todo!("T73: report whether any loaded item has truncated_group set")
    }

    /// Builds the context prompt for «Запустить агента» for the item `item_id`.
    ///
    /// The prompt is one introductory paragraph followed by structured `Key: value` lines:
    ///
    /// ```text
    /// Work on the item below from source module `demo` (Demo tasks).
    ///
    /// Module: demo
    /// Item: demo-1
    /// Title: Wire module tab into workspace
    /// Subtitle: hive
    /// State: todo
    /// Labels: core
    /// URL: https://...
    /// ```
    ///
    /// `Subtitle`, `State`, `Labels` and `URL` lines are included only when present. Returns
    /// `None` when the item is not in the loaded ready items.
    pub fn run_agent_prompt(&self, _item_id: &str) -> Option<String> {
        todo!("T73: build the agent context prompt for an item")
    }

    /// Explanatory text for an empty, loading, error or disabled tab, or `None` when rows are
    /// shown.
    pub fn empty_text(&self) -> Option<String> {
        todo!("T73: return explanatory text for empty, loading, error or disabled tabs")
    }
}
