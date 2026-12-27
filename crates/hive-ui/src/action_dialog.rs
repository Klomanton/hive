//! Action confirmation dialog view model (T74, spec §9.2, §12, UC-5).
//!
//! A dialog is built from an [`ActionSpec`] and keeps one [`FormField`] per declared field. The
//! state machine is `Editing -> Previewing (dry-run) -> Submitting -> Done/Failed`, with
//! `Cancelled` reachable from any non-terminal state. Per spec §9.2 any [`hive_mod_api::SideEffect::Write`]
//! dialog always requires confirmation: the user reviews the payload preview and confirms
//! explicitly, and rejecting the dialog changes nothing.

use hive_mod_api::{ActionResult, ActionSpec, FieldKind, FieldSpec, ModuleError, SideEffect};
use serde_json::{Map, Value};

use crate::i18n;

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
    pub fn new(spec: FieldSpec) -> Self {
        Self {
            spec,
            text: String::new(),
            selected: None,
        }
    }

    /// Options of a select field; empty for text and duration fields.
    pub fn options(&self) -> &[String] {
        match &self.spec.kind {
            FieldKind::Select { options } => options.as_slice(),
            FieldKind::Text | FieldKind::Duration => &[],
        }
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
    fields: Vec<FormField>,
    #[allow(dead_code)]
    preview: Option<Value>,
}

impl ActionDialog {
    /// Builds a dialog in [`ActionDialogState::Editing`] with one blank form field per spec field.
    pub fn from_spec(spec: ActionSpec) -> Self {
        let fields = spec.fields.iter().cloned().map(FormField::new).collect();
        Self {
            spec,
            state: ActionDialogState::Editing,
            fields,
            preview: None,
        }
    }

    /// Form fields in the order declared by the action spec.
    pub fn fields(&self) -> &[FormField] {
        &self.fields
    }

    /// True when this dialog must be confirmed before the host may perform the action.
    /// Any [`hive_mod_api::SideEffect::Write`] action always requires confirmation in v1 (spec §9.2).
    pub fn requires_confirmation(&self) -> bool {
        self.spec.side_effect == SideEffect::Write || self.spec.requires_confirmation
    }

    /// Sets the text of a `Text` or `Duration` field. Unknown ids and select fields are errors.
    pub fn set_text(&mut self, field_id: &str, value: impl Into<String>) -> Result<(), String> {
        let field = self
            .fields
            .iter_mut()
            .find(|field| field.spec.id == field_id)
            .ok_or_else(|| format!("{}: {field_id}", i18n::action_dialog_unknown_field()))?;
        match field.spec.kind {
            FieldKind::Text | FieldKind::Duration => {
                field.text = value.into();
                Ok(())
            }
            FieldKind::Select { .. } => Err(format!(
                "{}: {field_id}",
                i18n::action_dialog_not_text_field()
            )),
        }
    }

    /// Selects an option index of a `Select` field. Unknown ids, other kinds and out-of-range
    /// indexes are errors.
    pub fn select(&mut self, field_id: &str, index: usize) -> Result<(), String> {
        let field = self
            .fields
            .iter_mut()
            .find(|field| field.spec.id == field_id)
            .ok_or_else(|| format!("{}: {field_id}", i18n::action_dialog_unknown_field()))?;
        match &field.spec.kind {
            FieldKind::Select { options } => {
                if index >= options.len() {
                    return Err(format!(
                        "{}: {field_id} ({index})",
                        i18n::action_dialog_option_out_of_range()
                    ));
                }
                field.selected = Some(index);
                Ok(())
            }
            FieldKind::Text | FieldKind::Duration => Err(format!(
                "{}: {field_id}",
                i18n::action_dialog_not_select_field()
            )),
        }
    }

    /// Validates required fields and duration syntax.
    pub fn validate(&self) -> Result<(), String> {
        for field in &self.fields {
            let id = field.spec.id.as_str();
            match &field.spec.kind {
                FieldKind::Text => {
                    if field.spec.required && field.text.trim().is_empty() {
                        return Err(format!("{}: {id}", i18n::action_dialog_field_required()));
                    }
                }
                FieldKind::Duration => {
                    let text = field.text.trim();
                    if text.is_empty() {
                        if field.spec.required {
                            return Err(format!("{}: {id}", i18n::action_dialog_field_required()));
                        }
                    } else {
                        parse_duration_minutes(text).map_err(|reason| format!("{reason}: {id}"))?;
                    }
                }
                FieldKind::Select { options } => {
                    if let Some(index) = field.selected {
                        if index >= options.len() {
                            return Err(format!(
                                "{}: {id}",
                                i18n::action_dialog_invalid_selection()
                            ));
                        }
                    } else if field.spec.required {
                        return Err(format!("{}: {id}", i18n::action_dialog_field_required()));
                    }
                }
            }
        }
        Ok(())
    }

    /// Builds the JSON object mapping field id to value: text as a string, duration as the
    /// number of minutes, select as the selected option string. Empty optional fields are
    /// omitted.
    pub fn payload_preview(&self) -> Result<Value, String> {
        self.validate()?;
        let mut payload = Map::new();
        for field in &self.fields {
            let id = field.spec.id.as_str();
            match &field.spec.kind {
                FieldKind::Text => {
                    if !field.text.trim().is_empty() {
                        payload.insert(id.to_owned(), Value::String(field.text.clone()));
                    }
                }
                FieldKind::Duration => {
                    let text = field.text.trim();
                    if !text.is_empty() {
                        let minutes = parse_duration_minutes(text)
                            .map_err(|reason| format!("{reason}: {id}"))?;
                        payload.insert(id.to_owned(), Value::from(minutes));
                    }
                }
                FieldKind::Select { options } => {
                    if let Some(index) = field.selected {
                        let option = options.get(index).ok_or_else(|| {
                            format!("{}: {id}", i18n::action_dialog_invalid_selection())
                        })?;
                        payload.insert(id.to_owned(), Value::String(option.clone()));
                    }
                }
            }
        }
        Ok(Value::Object(payload))
    }

    /// Validates the form, transitions to [`ActionDialogState::Previewing`] and returns the
    /// payload preview to send for a dry-run request.
    pub fn request_dry_run(&mut self) -> Result<Value, String> {
        if matches!(
            self.state,
            ActionDialogState::Cancelled
                | ActionDialogState::Done(_)
                | ActionDialogState::Failed(_)
                | ActionDialogState::Submitting
        ) {
            return Err(i18n::action_dialog_invalid_payload().to_owned());
        }
        let payload = self.payload_preview()?;
        self.preview = Some(payload.clone());
        self.state = ActionDialogState::Previewing;
        Ok(payload)
    }

    /// Confirms the action; only valid from [`ActionDialogState::Previewing`]. Returns the
    /// resulting state and leaves it unchanged when confirmation is rejected.
    pub fn confirm(&mut self) -> ActionDialogState {
        if self.state == ActionDialogState::Previewing {
            self.state = ActionDialogState::Submitting;
        }
        self.state.clone()
    }

    /// Cancels the dialog from any non-terminal state; terminal states are unchanged. Returns the
    /// resulting state.
    pub fn cancel(&mut self) -> ActionDialogState {
        if !matches!(
            self.state,
            ActionDialogState::Done(_)
                | ActionDialogState::Failed(_)
                | ActionDialogState::Cancelled
        ) {
            self.state = ActionDialogState::Cancelled;
        }
        self.state.clone()
    }

    /// Applies a module response: a dry-run result keeps the dialog in
    /// [`ActionDialogState::Previewing`], a real result moves to
    /// [`ActionDialogState::Done`] with the message, an error moves to
    /// [`ActionDialogState::Failed`] with the reason. Cancelled dialogs never become `Done`.
    pub fn apply_result(&mut self, result: Result<ActionResult, ModuleError>) -> ActionDialogState {
        if self.state == ActionDialogState::Cancelled {
            return ActionDialogState::Cancelled;
        }
        match result {
            Ok(result) if result.dry_run => {
                self.state = ActionDialogState::Previewing;
            }
            Ok(result) => {
                self.state = ActionDialogState::Done(result.message);
            }
            Err(error) => {
                self.state = ActionDialogState::Failed(error.to_string());
            }
        }
        self.state.clone()
    }
}

/// Parses a duration written as minutes (`45`, `90m`) or hours (`1h`, `1h30m`) into minutes.
fn parse_duration_minutes(text: &str) -> Result<u64, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "{}: {trimmed}",
            i18n::action_dialog_invalid_duration()
        ));
    }
    if trimmed.chars().all(|character| character.is_ascii_digit()) {
        let minutes: u64 = trimmed
            .parse()
            .map_err(|_| i18n::action_dialog_invalid_duration().to_owned())?;
        if minutes == 0 {
            return Err(i18n::action_dialog_invalid_duration().to_owned());
        }
        return Ok(minutes);
    }

    let mut rest = trimmed;
    let mut total: u64 = 0;
    let mut tokens = 0usize;
    while !rest.is_empty() {
        let digits_end = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits_end == 0 {
            return Err(i18n::action_dialog_invalid_duration().to_owned());
        }
        let number: u64 = rest[..digits_end]
            .parse()
            .map_err(|_| i18n::action_dialog_invalid_duration().to_owned())?;
        rest = &rest[digits_end..];
        let mut chars = rest.chars();
        let Some(unit) = chars.next() else {
            return Err(i18n::action_dialog_invalid_duration().to_owned());
        };
        rest = chars.as_str();
        let minutes = match unit {
            'h' => number
                .checked_mul(60)
                .ok_or_else(|| i18n::action_dialog_invalid_duration().to_owned())?,
            'm' => number,
            _ => return Err(i18n::action_dialog_invalid_duration().to_owned()),
        };
        total = total
            .checked_add(minutes)
            .ok_or_else(|| i18n::action_dialog_invalid_duration().to_owned())?;
        tokens += 1;
    }
    if tokens == 0 || total == 0 {
        return Err(i18n::action_dialog_invalid_duration().to_owned());
    }
    Ok(total)
}
