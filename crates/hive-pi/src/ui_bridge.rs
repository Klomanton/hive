//! Bridge between pi `extension_ui_request` records and the user-facing dialog queue (T12).
//!
//! Spec §5.4 rules:
//! - `select`, `confirm`, `input` and `editor` block the extension until answered; they are
//!   queued FIFO and make the session `waiting_user`.
//! - `notify`, `setStatus`, `setTitle` and `set_editor_text` are fire-and-forget: they never
//!   expect a response and never enter the dialog queue.
//! - A `timeout` (milliseconds) is honoured by answering `cancelled: true` when it expires.
//! - Request content must not be logged at `info` level; only [`safe_log_line`] is safe there.
//!   The full payload may be logged at `debug` level only.

use std::collections::VecDeque;

use hive_core::config::UiPolicy;
use hive_core::SessionState;

use crate::ui::{ExtensionUiRequest, ExtensionUiResponse};

/// Methods that are trusted for `ui_policy = auto-trust-safe` (spec §5.4).
///
/// They are all fire-and-forget, so trusting them only suppresses the UI: they never enter
/// the dialog queue and never produce an `extension_ui_response`.
pub const TRUSTED_METHODS: [&str; 3] = ["notify", "setStatus", "setTitle"];

/// Result of submitting one `extension_ui_request` to the bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// A blocking dialog (`select`/`confirm`/`input`/`editor`) was queued for the user.
    Dialog,
    /// A fire-and-forget request that should be shown (or ignored) without a response.
    FireAndForget,
    /// A trusted fire-and-forget request short-circuited by [`UiPolicy::AutoTrustSafe`].
    ///
    /// No dialog is shown and no `extension_ui_response` is sent: trusted methods never block.
    AutoAcknowledged,
}

/// True for the trusted auto-answer allow-list: `notify`, `setStatus`, `setTitle` (spec §5.4).
///
/// `set_editor_text` is fire-and-forget but deliberately not trusted.
pub fn is_trusted_method(_method: &str) -> bool {
    todo!("T12: check the trusted auto-answer allow-list (notify, setStatus, setTitle)")
}

/// The four methods that block until the client sends an `extension_ui_response`.
pub fn blocking_methods() -> [&'static str; 4] {
    todo!("T12: return the blocking dialog method names")
}

/// One blocking request waiting in the FIFO queue.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingRequest {
    pub request: ExtensionUiRequest,
    /// Arrival time on the bridge clock, in milliseconds.
    pub arrived_ms: u64,
    /// Absolute expiration time derived from the request `timeout`, if any.
    pub deadline_ms: Option<u64>,
}

/// FIFO queue of blocking extension UI requests.
///
/// Trusted requests never enter the queue; untrusted dialogs always do, regardless of the
/// configured [`UiPolicy`]. The queue head is the dialog shown in the UI.
#[derive(Debug, Default)]
pub struct UiBridge {
    #[allow(dead_code)]
    queue: VecDeque<PendingRequest>,
}

impl UiBridge {
    /// Creates an empty bridge.
    pub fn new() -> Self {
        todo!("T12: create an empty extension UI bridge")
    }

    /// Submits one request.
    ///
    /// Blocking methods are queued with `deadline_ms = now_ms + timeout` and return
    /// [`SubmitOutcome::Dialog`]. Trusted fire-and-forget methods under
    /// [`UiPolicy::AutoTrustSafe`] return [`SubmitOutcome::AutoAcknowledged`] without UI;
    /// other fire-and-forget (and unknown forward-compatible) methods return
    /// [`SubmitOutcome::FireAndForget`]. Non-blocking requests are never queued, and a policy
    /// never auto-answers a blocking dialog.
    pub fn submit(
        &mut self,
        _request: ExtensionUiRequest,
        _now_ms: u64,
        _policy: UiPolicy,
    ) -> SubmitOutcome {
        todo!("T12: queue blocking requests, classify fire-and-forget and apply ui_policy")
    }

    /// The FIFO head shown in the UI, if any request is pending.
    pub fn pending(&self) -> Option<&PendingRequest> {
        todo!("T12: return the front request of the dialog queue")
    }

    /// Number of blocking requests waiting in the queue.
    pub fn pending_len(&self) -> usize {
        todo!("T12: return the dialog queue length")
    }

    /// True when `id` is currently queued.
    pub fn contains(&self, _id: &str) -> bool {
        todo!("T12: check whether a request id is queued")
    }

    /// Removes the request with `id` from the queue after the user answered it.
    ///
    /// Returns `false` when no such request is pending.
    pub fn answer(&mut self, _id: &str, _response: ExtensionUiResponse) -> bool {
        todo!("T12: remove an answered request from the dialog queue")
    }

    /// Removes every request whose deadline is `<= now_ms` and returns the `cancelled`
    /// responses to send back to pi.
    pub fn expire(&mut self, _now_ms: u64) -> Vec<ExtensionUiResponse> {
        todo!("T12: expire due requests and return cancelled responses")
    }

    /// Maps the base session state to [`SessionState::WaitingUser`] while the queue is non-empty.
    pub fn state(&self, _base: SessionState) -> SessionState {
        todo!("T12: return waiting_user while a dialog is pending, otherwise the base state")
    }
}

/// Log-safe summary of a UI request: id, method and payload field names only.
///
/// The request content (title, message, options, value) may contain task text and must not be
/// logged at `info` level (spec §5.4, §13). The full payload is only for `debug` logging.
pub fn safe_log_line(_request: &ExtensionUiRequest) -> String {
    todo!("T12: format id, method and payload field names without any payload values")
}
