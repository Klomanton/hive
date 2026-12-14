//! Mapping from pi events to hive session states, see spec §7.
//!
//! The functions are pure; T3/T12 fill in the implementation.

use hive_core::SessionState;

use crate::event::Event;
use crate::ui::{ExtensionUiRequest, ExtensionUiResponse};

/// New state after one pi event. `agent_end` is not terminal; only `agent_settled` is.
pub fn state_transition(_current: SessionState, _event: &Event) -> SessionState {
    todo!("T3: map pi events (agent_start/agent_settled/compaction) to SessionState per spec §7")
}

/// A blocking extension UI request moves the session to `waiting_user`.
pub fn apply_ui_request(_current: SessionState, _request: &ExtensionUiRequest) -> SessionState {
    todo!("T12: blocking extension_ui_request must move the session to waiting_user")
}

/// An answered or cancelled extension UI request returns the session to `running`.
pub fn apply_ui_response(_current: SessionState, _response: &ExtensionUiResponse) -> SessionState {
    todo!("T12: extension_ui_response must clear waiting_user")
}

/// Human-readable provider failure reason (quota, balance, network) found in an error message.
pub fn provider_error_reason(_event: &Event) -> Option<String> {
    todo!("T3: extract the provider error reason from an assistant message_end / agent_settled")
}
