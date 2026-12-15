//! Mapping from pi events to hive session states, see spec §7.
//!
//! The functions are pure; the extension UI helpers are part of T12.

use hive_core::SessionState;
use serde_json::Value;

use crate::event::Event;
use crate::ui::{ExtensionUiRequest, ExtensionUiResponse};

/// New state after one pi event. `agent_end` is not terminal; only `agent_settled` is.
///
/// `agent_start` → `running`; `agent_settled` → `done`, or `stopped` when aborted; a provider
/// error in `message_end` → `error` and stays `error` across the final `agent_settled`.
pub fn state_transition(current: SessionState, event: &Event) -> SessionState {
    match event {
        Event::AgentStart => SessionState::Running,
        Event::AgentSettled { aborted } => {
            if *aborted {
                SessionState::Stopped
            } else if current == SessionState::Error {
                SessionState::Error
            } else {
                SessionState::Done
            }
        }
        Event::MessageEnd { message } => match stop_reason(message) {
            Some("error") => SessionState::Error,
            Some("aborted") if current != SessionState::Error => SessionState::Stopped,
            _ => current,
        },
        Event::CompactionStart { .. } => SessionState::Compacting,
        Event::CompactionEnd { .. } => match current {
            SessionState::Compacting => SessionState::Running,
            other => other,
        },
        // Retries (`auto_retry_*`, `summarization_retry_*`) and `agent_end` never change status.
        _ => current,
    }
}

/// A blocking extension UI request moves the session to `waiting_user`.
pub fn apply_ui_request(current: SessionState, request: &ExtensionUiRequest) -> SessionState {
    if request.is_blocking() {
        SessionState::WaitingUser
    } else {
        current
    }
}

/// An answered or cancelled extension UI request returns the session to `running`.
pub fn apply_ui_response(current: SessionState, _response: &ExtensionUiResponse) -> SessionState {
    if current == SessionState::WaitingUser {
        SessionState::Running
    } else {
        current
    }
}

/// Human-readable provider failure reason (quota, balance, network) found in an error message.
pub fn provider_error_reason(event: &Event) -> Option<String> {
    let message = match event {
        Event::MessageEnd { message } => message,
        Event::TurnEnd { message, .. } => message,
        _ => return None,
    };
    if stop_reason(message) != Some("error") {
        return None;
    }
    let raw = message
        .get("errorMessage")
        .and_then(Value::as_str)
        .or_else(|| message.get("error").and_then(Value::as_str))?
        .trim();
    if raw.is_empty() {
        return Some("provider error".to_owned());
    }
    let reason = raw
        .strip_prefix("Provider error:")
        .or_else(|| raw.strip_prefix("Error:"))
        .map(str::trim)
        .unwrap_or(raw);
    Some(reason.to_owned())
}

/// True when a provider error reason looks like a quota/balance/rate-limit failure.
///
/// Network, 5xx and invalid-model errors are not quota errors and must not be pushed into the
/// daemon's quota log.
pub fn is_quota_error(reason: &str) -> bool {
    let lower = reason.to_lowercase();
    [
        "quota",
        "balance",
        "insufficient",
        "limit",
        "credit",
        "429",
        "402",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn stop_reason(message: &Value) -> Option<&str> {
    message.get("stopReason").and_then(Value::as_str)
}
