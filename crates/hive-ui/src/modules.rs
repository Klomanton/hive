//! Universal source-module tab view model (T73, spec §9.1–9.3, §12).
//!
//! Every configured module gets its own [`ModuleTab`]. Tabs are independent: an error, timeout
//! or panic of one module only marks that tab as failed while sessions and other tabs keep
//! working. Items keep the order returned by the module — [`ModuleTab::groups`] groups them by
//! `subtitle` (project/board/column) without reordering, and [`ModuleTab::items`] applies the
//! tab filters.

use std::collections::HashMap;

use hive_mod_api::{ActionSpec, Item, Module};

use crate::i18n;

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
    actions: HashMap<String, Vec<ActionSpec>>,
}

impl ModuleTab {
    /// Creates a tab in [`ModuleTabState::Loading`] with no filters and no actions.
    pub fn new(module_id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            module_id: module_id.into(),
            display_name: display_name.into(),
            state: ModuleTabState::Loading,
            query: None,
            state_filter: None,
            label_filter: None,
            actions: HashMap::new(),
        }
    }

    /// Replaces the tab state with [`ModuleTabState::Ready`] and the fetched items.
    pub fn set_items(&mut self, items: Vec<Item>) {
        self.state = ModuleTabState::Ready(items);
    }

    /// Marks the tab as failed with a human-readable reason; other tabs are unaffected.
    pub fn set_error(&mut self, reason: impl Into<String>) {
        self.state = ModuleTabState::Error(reason.into());
    }

    /// Marks the tab as disabled (module disabled in config or empty registry).
    pub fn set_disabled(&mut self) {
        self.state = ModuleTabState::Disabled;
    }

    /// Collects per-item action specs for all current items via [`Module::actions`].
    pub fn set_actions(&mut self, module: &dyn Module) {
        let items = match &self.state {
            ModuleTabState::Ready(items) => items.clone(),
            _ => return,
        };
        for item in items {
            let actions = module.actions(&item);
            self.actions.insert(item.id.clone(), actions);
        }
    }

    /// Sets action specs for one item directly (for tests and cached describes).
    pub fn set_item_actions(&mut self, item_id: impl Into<String>, actions: Vec<ActionSpec>) {
        self.actions.insert(item_id.into(), actions);
    }

    /// Rows after applying the tab filters, preserving item order.
    pub fn items(&self) -> Vec<ItemRow> {
        let ModuleTabState::Ready(items) = &self.state else {
            return Vec::new();
        };
        let query = self
            .query
            .as_deref()
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .map(str::to_lowercase);
        let state_filter = self
            .state_filter
            .as_deref()
            .map(str::trim)
            .filter(|filter| !filter.is_empty())
            .map(str::to_lowercase);
        let label_filter = self
            .label_filter
            .as_deref()
            .map(str::trim)
            .filter(|filter| !filter.is_empty())
            .map(str::to_lowercase);

        items
            .iter()
            .filter(|item| {
                if let Some(query) = &query {
                    let title_matches = item.title.to_lowercase().contains(query);
                    let id_matches = item.id.to_lowercase().contains(query);
                    if !title_matches && !id_matches {
                        return false;
                    }
                }
                if let Some(state_filter) = &state_filter {
                    let matches = item
                        .state
                        .as_deref()
                        .is_some_and(|state| state.to_lowercase() == *state_filter);
                    if !matches {
                        return false;
                    }
                }
                if let Some(label_filter) = &label_filter {
                    let matches = item
                        .labels
                        .iter()
                        .any(|label| label.to_lowercase() == *label_filter);
                    if !matches {
                        return false;
                    }
                }
                true
            })
            .map(|item| ItemRow {
                id: item.id.clone(),
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                state: item.state.clone(),
                labels: item.labels.clone(),
                url: item.url.clone(),
                truncated_group: item.truncated_group,
                actions: self.actions.get(&item.id).cloned().unwrap_or_default(),
            })
            .collect()
    }

    /// Rows grouped by `subtitle`, preserving the order of first appearance and item order
    /// within each group. Filters are applied before grouping.
    pub fn groups(&self) -> Vec<ItemGroup> {
        let mut groups: Vec<ItemGroup> = Vec::new();
        for row in self.items() {
            let subtitle = row.subtitle.clone();
            if let Some(group) = groups.iter_mut().find(|group| group.subtitle == subtitle) {
                group.items.push(row);
            } else {
                groups.push(ItemGroup {
                    subtitle,
                    items: vec![row],
                });
            }
        }
        groups
    }

    /// True when any loaded item belongs to a truncated group (`truncated_group`).
    pub fn has_truncated_marker(&self) -> bool {
        match &self.state {
            ModuleTabState::Ready(items) => items.iter().any(|item| item.truncated_group),
            _ => false,
        }
    }

    /// Builds the context prompt for the run-agent action for the item `item_id`.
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
    pub fn run_agent_prompt(&self, item_id: &str) -> Option<String> {
        let ModuleTabState::Ready(items) = &self.state else {
            return None;
        };
        let item = items.iter().find(|item| item.id == item_id)?;
        let mut prompt = format!(
            "Work on the item below from source module `{}` ({}).\n\nModule: {}\nItem: {}\nTitle: {}",
            self.module_id, self.display_name, self.module_id, item.id, item.title
        );
        if let Some(subtitle) = item
            .subtitle
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            prompt.push_str(&format!("\nSubtitle: {subtitle}"));
        }
        if let Some(state) = item
            .state
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            prompt.push_str(&format!("\nState: {state}"));
        }
        if !item.labels.is_empty() {
            let labels = item
                .labels
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            prompt.push_str(&format!("\nLabels: {labels}"));
        }
        if let Some(url) = item.url.as_deref().filter(|value| !value.trim().is_empty()) {
            prompt.push_str(&format!("\nURL: {url}"));
        }
        Some(prompt)
    }

    /// Explanatory text for an empty, loading, error or disabled tab, or `None` when rows are
    /// shown.
    pub fn empty_text(&self) -> Option<String> {
        match &self.state {
            ModuleTabState::Loading => Some(i18n::modules_loading().to_owned()),
            ModuleTabState::Disabled => Some(i18n::modules_disabled().to_owned()),
            ModuleTabState::Error(reason) => {
                Some(format!("{}: {reason}", i18n::modules_failed_prefix()))
            }
            ModuleTabState::Ready(items) => {
                if items.is_empty() {
                    Some(i18n::modules_no_items().to_owned())
                } else if self.items().is_empty() {
                    Some(i18n::modules_no_match().to_owned())
                } else {
                    None
                }
            }
        }
    }
}
