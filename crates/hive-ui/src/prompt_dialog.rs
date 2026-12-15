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
    pub fn from_request(_request: &ExtensionUiRequest) -> Self {
        todo!("T12: build a PromptDialog from an extension_ui_request")
    }

    /// Builds the response for the current dialog state.
    ///
    /// `select`, `input` and `editor` return `extension_ui_response` with `value`; `confirm`
    /// returns `confirmed`. For `select` the selected option text is used (empty when nothing
    /// is selected).
    pub fn submit(&self) -> ExtensionUiResponse {
        todo!("T12: produce the extension_ui_response for the current dialog state")
    }

    /// Builds the cancelled response for this dialog.
    pub fn cancel(&self) -> ExtensionUiResponse {
        todo!("T12: produce a cancelled extension_ui_response")
    }

    /// Marks the dialog as expired (timeout elapsed) so the UI shows that state.
    pub fn mark_expired(&mut self) {
        todo!("T12: mark the dialog state as Expired")
    }
}

/// FIFO queue of prompt dialogs; the front dialog is the one shown in the UI.
#[derive(Debug, Clone, Default)]
pub struct DialogQueue {
    #[allow(dead_code)]
    queue: VecDeque<PromptDialog>,
}

impl DialogQueue {
    /// Creates an empty dialog queue.
    pub fn new() -> Self {
        todo!("T12: create an empty DialogQueue")
    }

    /// Appends a dialog at the tail of the queue.
    pub fn push(&mut self, _dialog: PromptDialog) {
        todo!("T12: push a dialog onto the queue")
    }

    /// The dialog currently shown (FIFO head).
    pub fn front(&self) -> Option<&PromptDialog> {
        todo!("T12: return the front dialog")
    }

    /// Number of queued dialogs.
    pub fn len(&self) -> usize {
        todo!("T12: return the dialog queue length")
    }

    /// True when no dialog is queued.
    pub fn is_empty(&self) -> bool {
        todo!("T12: report whether the dialog queue is empty")
    }

    /// Removes and returns the dialog with `id`, if present.
    pub fn remove(&mut self, _id: &str) -> Option<PromptDialog> {
        todo!("T12: remove a dialog by request id")
    }
}
