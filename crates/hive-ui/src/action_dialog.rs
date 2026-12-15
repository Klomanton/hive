//! Action confirmation dialog view model (T74, spec §9.2, §12, UC-5).
//!
//! A dialog is built from an [`ActionSpec`] and keeps one [`FormField`] per declared field. The
//! state machine is `Editing -> Previewing (dry-run) -> Submitting -> Done/Failed`, with
//! `Cancelled` reachable from any non-terminal state. Per spec §9.2 any [`hive_mod_api::SideEffect::Write`]
//! dialog always requires confirmation: the user reviews the payload preview and confirms
//! explicitly, and rejecting the dialog changes nothing.

use hive_mod_api::{ActionResult, ActionSpec, FieldSpec, ModuleError};

/// State of an action dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionDialogState {
    /// Fields are editable and no preview has been requested yet.
    Editing,
    /// The payload preview is shown (dry-run); waiting for confirmation.
    Previewing,
    /// The user confirmed and the action is queued/submitting.
    Submitting,
    /// The action completed with a message.
    Done(String),
    /// The action failed with a human-readable reason.
    Failed(String),
    /// The user rejected/cancelled the action; no mutation is performed.
    Cancelled,
}

/// Editable value of one action field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub spec: FieldSpec,
    /// Text value for [`hive_mod_api::FieldKind::Text`] and [`FieldKind::Duration`].
    pub text: String,
    /// Selected option index for [`hive_mod_api::FieldKind::Select`].
    pub selected: Option<usize>,
}

impl FormField {
    /// Creates an empty field value for `spec`.
    pub fn new(_spec: FieldSpec) -> Self {
        todo!("T74: create an empty form field for a field spec")
    }

    /// Options of a select field; empty for text and duration fields.
    pub fn options(&self) -> &[String] {
        todo!("T74: return select options or an empty slice")
    }
}

/// View model of an action confirmation dialog.
///
/// Duration fields accept a duration written as minutes (`"45"`, `"90m"`) or hours (`"1h"`,
/// `"1h30m"`); [`ActionDialog::payload_preview`] sends the parsed number of minutes. Select
/// fields store an option index and the payload uses the selected option string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionDialog {
    pub spec: ActionSpec,
    pub state: ActionDialogState,
    #[allow(dead_code)]
    fields: Vec<FormField>,
    #[allow(dead_code)]
    preview: Option<serde_json::Value>,
}

impl ActionDialog {
    /// Builds a dialog in [`ActionDialogState::Editing`] with one blank form field per spec field.
    pub fn from_spec(_spec: ActionSpec) -> Self {
        todo!("T74: build an editing dialog from an action spec")
    }

    /// Form fields in the order declared by the action spec.
    pub fn fields(&self) -> &[FormField] {
        todo!("T74: return the dialog form fields")
    }

    /// True when this dialog must be confirmed before the host may perform the action.
    /// Any [`hive_mod_api::SideEffect::Write`] action always requires confirmation in v1 (spec §9.2).
    pub fn requires_confirmation(&self) -> bool {
        todo!("T74: report whether the action requires explicit confirmation")
    }

    /// Sets the text of a `Text` or `Duration` field. Unknown ids and select fields are errors.
    pub fn set_text(&mut self, _field_id: &str, _value: impl Into<String>) -> Result<(), String> {
        todo!("T74: set a text or duration field value")
    }

    /// Selects an option index of a `Select` field. Unknown ids, other kinds and out-of-range
    /// indexes are errors.
    pub fn select(&mut self, _field_id: &str, _index: usize) -> Result<(), String> {
        todo!("T74: select a select-field option index")
    }

    /// Validates required fields and duration syntax.
    pub fn validate(&self) -> Result<(), String> {
        todo!("T74: validate required fields and duration syntax")
    }

    /// Builds the JSON object mapping field id to value: text as a string, duration as the
    /// number of minutes, select as the selected option string. Empty optional fields are
    /// omitted.
    pub fn payload_preview(&self) -> Result<serde_json::Value, String> {
        todo!("T74: build the JSON payload from the current form values")
    }

    /// Validates the form, transitions to [`ActionDialogState::Previewing`] and returns the
    /// payload preview to send for a dry-run request.
    pub fn request_dry_run(&mut self) -> Result<serde_json::Value, String> {
        todo!("T74: validate and enter the dry-run preview state")
    }

    /// Confirms the action; only valid from [`ActionDialogState::Previewing`]. Returns the
    /// resulting state and leaves it unchanged when confirmation is rejected.
    pub fn confirm(&mut self) -> ActionDialogState {
        todo!("T74: confirm a previewed action and move to Submitting")
    }

    /// Cancels the dialog from any non-terminal state; terminal states are unchanged. Returns the
    /// resulting state.
    pub fn cancel(&mut self) -> ActionDialogState {
        todo!("T74: cancel the dialog without performing the action")
    }

    /// Applies a module response: a dry-run result keeps the dialog in
    /// [`ActionDialogState::Previewing`], a real result moves to
    /// [`ActionDialogState::Done`] with the message, an error moves to
    /// [`ActionDialogState::Failed`] with the reason. Cancelled dialogs never become `Done`.
    pub fn apply_result(
        &mut self,
        _result: Result<ActionResult, ModuleError>,
    ) -> ActionDialogState {
        todo!("T74: apply a dry-run or real action result to the dialog state")
    }
}
