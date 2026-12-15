//! hive module contract: items, actions, registry.

pub mod action;
pub mod item;
pub mod module;
pub mod registry;

pub use action::{
    validate_action_spec, ActionResult, ActionSpec, FieldKind, FieldSpec, ModuleError, SideEffect,
};
pub use item::{FetchResult, Filter, Item, ItemDetail};
pub use module::{Capabilities, Health, Module};
pub use registry::{idempotency_key, is_valid_module_id, is_valid_semver, Registry};
