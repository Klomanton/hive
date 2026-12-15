//! Extension UI prompt dialog view model and FIFO dialog queue (T12, spec §5.4, §12).
//!
//! A dialog is built from one blocking `extension_ui_request` (`select`, `confirm`, `input` or
//! `editor`), holds the user's in-progress input and produces the matching
//! `extension_ui_response` on submit or cancel. Expired requests stay visible with
//! [`DialogState::Expired`] so the UI can show that the request timed out.

use std::collections::VecDeque;

use hive_pi::{ExtensionUiRequest, ExtensionUiResponse};

/// Kind-specific editable state of one prompt dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptDialogKind {
    /// `select`: the offered options and the highlighted index, if any.
    Select {
        options: Vec<String>,
        selected: Option<usize>,
    },
    /// `confirm`: yes/no prompt; `confirmed` is the current choice.
    Confirm { confirmed: bool },
    /// `input`: single-line text and whether Enter submits it.
    Input { text: String, submit: bool },
    /// `editor`: multi-line text.
    Editor { text: String },
}

/// Visual state of a prompt dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogState {
    /// Waiting for the user.
    Open,
    /// The request timeout elapsed; the dialog is shown as expired and cannot be answered.
    Expired,
}

/// View model of one extension UI dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptDialog {
    pub id: String,
    pub method: String,
    pub title: Option<String>,
    pub message: Option<String>,
    pub kind: PromptDialogKind,
    pub state: DialogState,
}

impl PromptDialog {
    /// Builds kind-aware dialog state from a blocking `extension_ui_request`.
    ///
    /// `select` copies the request options with no selection; `confirm` starts unconfirmed;
    /// `input` and `editor` start with the payload `value` (or empty) and empty editor state.
    pub fn from_request(request: &ExtensionUiRequest) -> Self {
        let kind = match request.method.as_str() {
            "select" => PromptDialogKind::Select {
                options: request.options().into_iter().map(str::to_owned).collect(),
                selected: None,
            },
            "confirm" => PromptDialogKind::Confirm { confirmed: false },
            "input" => PromptDialogKind::Input {
                text: payload_value(request),
                submit: false,
            },
            "editor" => PromptDialogKind::Editor {
                text: payload_value(request),
            },
            _ => PromptDialogKind::Input {
                text: String::new(),
                submit: false,
            },
        };
        Self {
            id: request.id.clone(),
            method: request.method.clone(),
            title: request.title().map(str::to_owned),
            message: request.message().map(str::to_owned),
            kind,
            state: DialogState::Open,
        }
    }

    /// Builds the response for the current dialog state.
    ///
    /// `select`, `input` and `editor` return `extension_ui_response` with `value`; `confirm`
    /// returns `confirmed`. For `select` the selected option text is used (empty when nothing
    /// is selected).
    pub fn submit(&self) -> ExtensionUiResponse {
        match &self.kind {
            PromptDialogKind::Select { options, selected } => {
                let value = selected
                    .and_then(|index| options.get(index))
                    .cloned()
                    .unwrap_or_default();
                ExtensionUiResponse::value(&self.id, value)
            }
            PromptDialogKind::Confirm { confirmed } => {
                ExtensionUiResponse::confirmed(&self.id, *confirmed)
            }
            PromptDialogKind::Input { text, .. } => {
                ExtensionUiResponse::value(&self.id, text.clone())
            }
            PromptDialogKind::Editor { text } => ExtensionUiResponse::value(&self.id, text.clone()),
        }
    }

    /// Builds the cancelled response for this dialog.
    pub fn cancel(&self) -> ExtensionUiResponse {
        ExtensionUiResponse::cancelled(&self.id)
    }

    /// Marks the dialog as expired (timeout elapsed) so the UI shows that state.
    pub fn mark_expired(&mut self) {
        self.state = DialogState::Expired;
    }
}

fn payload_value(request: &ExtensionUiRequest) -> String {
    request
        .payload
        .get("value")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// FIFO queue of prompt dialogs; the front dialog is the one shown in the UI.
#[derive(Debug, Clone, Default)]
pub struct DialogQueue {
    queue: VecDeque<PromptDialog>,
}

impl DialogQueue {
    /// Creates an empty dialog queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a dialog at the tail of the queue.
    pub fn push(&mut self, dialog: PromptDialog) {
        self.queue.push_back(dialog);
    }

    /// The dialog currently shown (FIFO head).
    pub fn front(&self) -> Option<&PromptDialog> {
        self.queue.front()
    }

    /// Mutable access to the dialog currently shown (FIFO head).
    pub fn front_mut(&mut self) -> Option<&mut PromptDialog> {
        self.queue.front_mut()
    }

    /// Mutable access to a queued dialog by request id.
    pub fn get_mut(&mut self, id: &str) -> Option<&mut PromptDialog> {
        self.queue.iter_mut().find(|dialog| dialog.id == id)
    }

    /// Number of queued dialogs.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// True when no dialog is queued.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Removes and returns the dialog with `id`, if present.
    pub fn remove(&mut self, id: &str) -> Option<PromptDialog> {
        let position = self.queue.iter().position(|dialog| dialog.id == id)?;
        self.queue.remove(position)
    }
}
