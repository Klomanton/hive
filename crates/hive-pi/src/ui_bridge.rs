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
pub fn is_trusted_method(method: &str) -> bool {
    TRUSTED_METHODS.contains(&method)
}

/// The four methods that block until the client sends an `extension_ui_response`.
pub fn blocking_methods() -> [&'static str; 4] {
    ["select", "confirm", "input", "editor"]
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
    queue: VecDeque<PendingRequest>,
}

impl UiBridge {
    /// Creates an empty bridge.
    pub fn new() -> Self {
        Self::default()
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
        request: ExtensionUiRequest,
        now_ms: u64,
        policy: UiPolicy,
    ) -> SubmitOutcome {
        if request.is_blocking() {
            let deadline_ms = request.timeout_ms().map(|timeout| now_ms + timeout);
            self.queue.push_back(PendingRequest {
                request,
                arrived_ms: now_ms,
                deadline_ms,
            });
            SubmitOutcome::Dialog
        } else if policy == UiPolicy::AutoTrustSafe && is_trusted_method(&request.method) {
            SubmitOutcome::AutoAcknowledged
        } else {
            SubmitOutcome::FireAndForget
        }
    }

    /// The FIFO head shown in the UI, if any request is pending.
    pub fn pending(&self) -> Option<&PendingRequest> {
        self.queue.front()
    }

    /// Number of blocking requests waiting in the queue.
    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    /// True when `id` is currently queued.
    pub fn contains(&self, id: &str) -> bool {
        self.queue.iter().any(|pending| pending.request.id == id)
    }

    /// Removes the request with `id` from the queue after the user answered it.
    ///
    /// Returns `false` when no such request is pending.
    pub fn answer(&mut self, id: &str, _response: ExtensionUiResponse) -> bool {
        let Some(position) = self
            .queue
            .iter()
            .position(|pending| pending.request.id == id)
        else {
            return false;
        };
        self.queue.remove(position);
        true
    }

    /// Removes every request whose deadline is `<= now_ms` and returns the `cancelled`
    /// responses to send back to pi.
    pub fn expire(&mut self, now_ms: u64) -> Vec<ExtensionUiResponse> {
        let mut expired = Vec::new();
        let mut remaining = VecDeque::with_capacity(self.queue.len());
        while let Some(pending) = self.queue.pop_front() {
            if pending
                .deadline_ms
                .is_some_and(|deadline| deadline <= now_ms)
            {
                expired.push(ExtensionUiResponse::cancelled(&pending.request.id));
            } else {
                remaining.push_back(pending);
            }
        }
        self.queue = remaining;
        expired
    }

    /// Maps the base session state to [`SessionState::WaitingUser`] while the queue is non-empty.
    pub fn state(&self, base: SessionState) -> SessionState {
        if self.queue.is_empty() {
            base
        } else {
            SessionState::WaitingUser
        }
    }
}

/// Log-safe summary of a UI request: id, method and payload field names only.
///
/// The request content (title, message, options, value) may contain task text and must not be
/// logged at `info` level (spec §5.4, §13). The full payload is only for `debug` logging.
pub fn safe_log_line(request: &ExtensionUiRequest) -> String {
    let mut fields: Vec<&str> = request.payload.keys().map(String::as_str).collect();
    fields.sort_unstable();
    format!(
        "extension_ui_request id={} method={} fields=[{}]",
        request.id,
        request.method,
        fields.join(",")
    )
}
