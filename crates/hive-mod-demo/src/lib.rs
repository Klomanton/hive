//! Demo source module, see spec §9.3.
//!
//! Items come from `crates/hive-testkit/fixtures/modules/demo_items.json`, the single source of
//! truth shared with e2e tests. State changes are kept in memory so tests can observe them through
//! `fetch` and `describe`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use hive_mod_api::{
    ActionResult, ActionSpec, Capabilities, FetchResult, FieldKind, FieldSpec, Filter, Health,
    Item, ItemDetail, Module, ModuleError, SideEffect,
};
use serde_json::{json, Value};

/// Fixture embedded at compile time; keep in sync with `hive-testkit` tests.
const ITEMS_JSON: &str = include_str!("../../hive-testkit/fixtures/modules/demo_items.json");

const ACTION_IN_PROGRESS: &str = "status.in_progress";
const ACTION_REVIEW: &str = "status.review";
const ACTION_COMMENT: &str = "comment";

/// Demo module with 20 fixture items and three actions.
#[derive(Debug)]
pub struct DemoModule {
    items: Vec<Item>,
    states: Mutex<HashMap<String, String>>,
    items_per_refresh: AtomicU32,
}

impl DemoModule {
    pub fn new() -> Self {
        let items: Vec<Item> =
            serde_json::from_str(ITEMS_JSON).expect("demo_items.json fixture is valid");
        Self {
            items,
            states: Mutex::new(HashMap::new()),
            items_per_refresh: AtomicU32::new(20),
        }
    }

    fn state_override(&self, item_id: &str) -> Option<String> {
        self.states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(item_id)
            .cloned()
    }

    fn with_current_state(&self, item: &Item) -> Item {
        let mut item = item.clone();
        if let Some(state) = self.state_override(&item.id) {
            item.state = Some(state);
        }
        item
    }

    fn find_item(&self, item_id: &str) -> Result<Item, ModuleError> {
        self.items
            .iter()
            .find(|item| item.id == item_id)
            .map(|item| self.with_current_state(item))
            .ok_or_else(|| ModuleError::NotFound(format!("demo item `{item_id}` not found")))
    }
}

impl Default for DemoModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for DemoModule {
    fn id(&self) -> &str {
        "demo"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn display_name(&self) -> &str {
        "Demo tasks"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            items: true,
            actions: true,
            refresh: true,
        }
    }

    fn fetch(&self, filter: &Filter) -> Result<FetchResult, ModuleError> {
        let query = filter.query.as_ref().map(|q| q.to_lowercase());
        let group = filter.group.as_ref().map(|g| g.to_lowercase());
        let mut items: Vec<Item> = self
            .items
            .iter()
            .map(|item| self.with_current_state(item))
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
            .collect();

        let limit = self.items_per_refresh.load(Ordering::SeqCst) as usize;
        let truncated = items.len() > limit;
        items.truncate(limit);

        Ok(FetchResult { items, truncated })
    }

    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError> {
        let item = self.find_item(item_id)?;
        let description = match &item.subtitle {
            Some(subtitle) => format!("Demo task from `{subtitle}`: {}", item.title),
            None => format!("Demo task: {}", item.title),
        };
        let actions = self.actions(&item);
        Ok(ItemDetail {
            item,
            description,
            fields: Vec::new(),
            actions,
        })
    }

    fn actions(&self, _item: &Item) -> Vec<ActionSpec> {
        vec![
            ActionSpec {
                id: ACTION_IN_PROGRESS.to_owned(),
                label: "Move to in progress".to_owned(),
                side_effect: SideEffect::Write,
                requires_confirmation: true,
                fields: Vec::new(),
                idempotent_per: Some("day".to_owned()),
                rate_limit_per_min: Some(5),
            },
            ActionSpec {
                id: ACTION_REVIEW.to_owned(),
                label: "Move to review".to_owned(),
                side_effect: SideEffect::Write,
                requires_confirmation: true,
                fields: Vec::new(),
                idempotent_per: Some("day".to_owned()),
                rate_limit_per_min: Some(5),
            },
            ActionSpec {
                id: ACTION_COMMENT.to_owned(),
                label: "Add comment".to_owned(),
                side_effect: SideEffect::Write,
                requires_confirmation: true,
                fields: vec![FieldSpec {
                    id: "text".to_owned(),
                    label: "Comment".to_owned(),
                    kind: FieldKind::Text,
                    required: true,
                }],
                idempotent_per: None,
                rate_limit_per_min: Some(5),
            },
        ]
    }

    fn perform(
        &self,
        action: &str,
        payload: &Value,
        dry_run: bool,
    ) -> Result<ActionResult, ModuleError> {
        if !matches!(action, ACTION_IN_PROGRESS | ACTION_REVIEW | ACTION_COMMENT) {
            return Err(ModuleError::Invalid(format!(
                "unknown demo action `{action}`"
            )));
        }

        let item_id = item_id_from_payload(payload)?;
        let _item = self.find_item(item_id)?;

        if item_id == "demo-error" {
            return Err(ModuleError::Failed(
                "intentional degradation: demo-error always fails".to_owned(),
            ));
        }

        let comment = if action == ACTION_COMMENT {
            Some(comment_text(payload).ok_or_else(|| {
                ModuleError::Invalid("comment action requires a non-empty `text` field".to_owned())
            })?)
        } else {
            None
        };

        let preview = json!({
            "module": self.id(),
            "item_id": item_id,
            "action": action,
            "payload": payload,
        });

        if dry_run {
            return Ok(ActionResult {
                message: format!("dry run: {action} on {item_id}"),
                dry_run: true,
                payload_preview: Some(preview),
            });
        }

        let message = match action {
            ACTION_IN_PROGRESS => {
                self.set_state(item_id, "in_progress");
                format!("{item_id} moved to in_progress")
            }
            ACTION_REVIEW => {
                self.set_state(item_id, "review");
                format!("{item_id} moved to review")
            }
            ACTION_COMMENT => format!(
                "comment added to {item_id}: {}",
                comment.unwrap_or_default()
            ),
            _ => unreachable!("action was validated above"),
        };

        Ok(ActionResult {
            message,
            dry_run: false,
            payload_preview: None,
        })
    }

    fn configure(&self, config: &toml::Value) -> Result<(), ModuleError> {
        let Some(table) = config.as_table() else {
            return Err(ModuleError::Invalid(
                "demo module config must be a table".to_owned(),
            ));
        };
        if let Some(value) = table.get("items_per_refresh") {
            let Some(items_per_refresh) = value.as_integer() else {
                return Err(ModuleError::Invalid(
                    "items_per_refresh must be an integer".to_owned(),
                ));
            };
            if !(1..=100).contains(&items_per_refresh) {
                return Err(ModuleError::Invalid(
                    "items_per_refresh must be between 1 and 100".to_owned(),
                ));
            }
            self.items_per_refresh
                .store(items_per_refresh as u32, Ordering::SeqCst);
        }
        Ok(())
    }

    fn health(&self) -> Health {
        Health::Ready
    }
}

impl DemoModule {
    fn set_state(&self, item_id: &str, state: &str) {
        self.states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(item_id.to_owned(), state.to_owned());
    }
}

fn item_id_from_payload(payload: &Value) -> Result<&str, ModuleError> {
    payload
        .get("item_id")
        .or_else(|| payload.get("itemId"))
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| ModuleError::Invalid("payload requires a string `item_id`".to_owned()))
}

fn comment_text(payload: &Value) -> Option<&str> {
    payload
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| {
            payload
                .get("fields")
                .and_then(|fields| fields.get("text"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|text| !text.is_empty())
}
