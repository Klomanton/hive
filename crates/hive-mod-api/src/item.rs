//! Universal item model returned by source modules, see spec §9.1.
//!
//! Items are serialized with `camelCase` field names so the same shape can be used by the UI and
//! the daemon IPC without a translation layer.

use serde::{Deserialize, Serialize};

use crate::action::{ActionSpec, FieldSpec};

/// A single item (task, card, ticket) of a module. `id` is unique within the module.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub title: String,
    /// Project, board or column the item belongs to, used for grouping in the UI.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// State as named by the source (for example `todo`, `in_progress`, `review`).
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    /// Browser link to the item in the source system.
    #[serde(default)]
    pub url: Option<String>,
    /// Set by a module when the source truncated the group this item belongs to.
    #[serde(default)]
    pub truncated_group: bool,
}

/// Filters passed to [`crate::Module::fetch`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// Free-form case-insensitive query matched against title and id.
    #[serde(default)]
    pub query: Option<String>,
    /// Optional group/subtitle filter.
    #[serde(default)]
    pub group: Option<String>,
}

/// Result of a module fetch.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchResult {
    pub items: Vec<Item>,
    /// True when the module dropped items because of its own limits.
    #[serde(default)]
    pub truncated: bool,
}

/// Detailed view of one item returned by [`crate::Module::describe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub item: Item,
    pub description: String,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub actions: Vec<ActionSpec>,
}
