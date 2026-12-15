//! Streaming semantics of `ChatModel` (spec §5.3).

use hive_core::SessionState;
use hive_pi::Event;
use hive_ui::chat::ChatModel;
use serde_json::json;

fn update(assistant_message_event: serde_json::Value) -> Event {
    Event::MessageUpdate {
        assistant_message_event,
        usage: json!({}),
    }
}

#[test]
fn text_end_replaces_accumulated_streaming_text() {
    let mut model = ChatModel::new();
    model.apply_event(&update(json!({"type": "text_delta", "delta": "Hel"})));
    model.apply_event(&update(json!({"type": "text_delta", "delta": "lo"})));
    assert_eq!(model.streaming_text(), "Hello");

    model.apply_event(&update(
        json!({"type": "text_end", "content": "Hello, final"}),
    ));
    assert_eq!(model.streaming_text(), "Hello, final");
}

#[test]
fn agent_settled_clears_streaming_text_without_message_end() {
    let mut model = ChatModel::new();
    model.apply_event(&Event::AgentStart);
    model.apply_event(&update(json!({"type": "text_delta", "delta": "partial"})));
    assert_eq!(model.streaming_text(), "partial");
    assert!(model.can_stop());

    model.apply_event(&Event::AgentSettled { aborted: false });
    assert!(model.streaming_text().is_empty());
    assert!(!model.can_stop());
}

#[test]
fn aborted_settle_clears_streaming_text_and_stop_request() {
    let mut model = ChatModel::new();
    model.apply_event(&Event::AgentStart);
    model.apply_event(&update(json!({"type": "text_delta", "delta": "partial"})));
    model.request_stop();
    assert!(model.stop_requested());

    model.apply_event(&Event::AgentSettled { aborted: true });
    assert!(model.streaming_text().is_empty());
    assert!(!model.can_stop());
    assert!(!model.stop_requested());
}

#[test]
fn session_state_drives_run_state_and_clears_streaming_when_settled() {
    let mut model = ChatModel::new();

    for state in [
        SessionState::Running,
        SessionState::WaitingUser,
        SessionState::Compacting,
    ] {
        model.apply_session_state(state);
        assert!(model.can_stop(), "expected can_stop for {state:?}");
    }

    model.request_stop();
    model.apply_event(&update(json!({"type": "text_delta", "delta": "live"})));
    assert_eq!(model.streaming_text(), "live");

    model.apply_session_state(SessionState::Error);
    assert!(!model.can_stop());
    assert!(!model.stop_requested());
    assert!(model.streaming_text().is_empty());

    for state in [
        SessionState::Created,
        SessionState::Queued,
        SessionState::Starting,
        SessionState::Idle,
        SessionState::Done,
        SessionState::Stopped,
        SessionState::Interrupted,
    ] {
        model.apply_session_state(state);
        assert!(!model.can_stop(), "expected !can_stop for {state:?}");
    }
}
