//! Action specifications and results, see spec §9.1 and §9.2.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Whether an action only reads or mutates the source system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffect {
    Read,
    Write,
}

/// Input field kind of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Duration,
    Select { options: Vec<String> },
}

/// Declaration of one input field of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldSpec {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
}

/// Declaration of an action available on an item.
///
/// Serializes with camelCase field names (`sideEffect`, `requiresConfirmation`, `fields`, ...).
/// Write actions must require confirmation; see [`ActionSpec::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionSpec {
    pub id: String,
    pub label: String,
    pub side_effect: SideEffect,
    /// Write actions are always confirmed by the user in v1.
    pub requires_confirmation: bool,
    pub fields: Vec<FieldSpec>,
    /// `"day"`, `"session"` or `None` (once), see [`crate::idempotency_key`].
    pub idempotent_per: Option<String>,
    pub rate_limit_per_min: Option<u32>,
}

impl ActionSpec {
    /// Validates the action declaration against the spec §9.2 invariants.
    ///
    /// A `Write` action must require confirmation, action id/label must be non-empty, and field
    /// ids must be non-empty and unique within the action.
    pub fn validate(&self) -> Result<(), ModuleError> {
        if self.id.trim().is_empty() {
            return Err(ModuleError::Invalid(
                "action id must not be empty".to_owned(),
            ));
        }
        if self.label.trim().is_empty() {
            return Err(ModuleError::Invalid(format!(
                "action `{}` must have a non-empty label",
                self.id
            )));
        }
        if self.side_effect == SideEffect::Write && !self.requires_confirmation {
            return Err(ModuleError::Invalid(format!(
                "write action `{}` must require confirmation",
                self.id
            )));
        }
        let mut field_ids = HashSet::new();
        for field in &self.fields {
            if field.id.trim().is_empty() {
                return Err(ModuleError::Invalid(format!(
                    "action `{}` has a field with an empty id",
                    self.id
                )));
            }
            if !field_ids.insert(field.id.as_str()) {
                return Err(ModuleError::Invalid(format!(
                    "action `{}` has duplicate field id `{}`",
                    self.id, field.id
                )));
            }
        }
        Ok(())
    }
}

/// Free-function form of [`ActionSpec::validate`].
pub fn validate_action_spec(spec: &ActionSpec) -> Result<(), ModuleError> {
    spec.validate()
}

/// Result of [`crate::Module::perform`].
///
/// Serialized with camelCase field names (`dryRun`, `payloadPreview`). The `modules.act` IPC
/// result embeds this serialized JSON as-is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub message: String,
    pub dry_run: bool,
    /// Payload preview returned for dry-run calls.
    #[serde(default)]
    pub payload_preview: Option<serde_json::Value>,
}

/// Errors returned by a module implementation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModuleError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("rejected: {0}")]
    Rejected(String),
    #[error("failed: {0}")]
    Failed(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
}
