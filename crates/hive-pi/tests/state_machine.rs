use hive_core::SessionState;
use hive_pi::{
    apply_ui_request, apply_ui_response, parse_record, provider_error_reason, state_transition,
    Event, ExtensionUiResponse, Record,
};
use hive_testkit::{pi_fixture, read_lines};

fn fixture_events(name: &str) -> Vec<Event> {
    read_lines(pi_fixture(name))
        .expect("read fixture")
        .into_iter()
        .filter_map(|line| match parse_record(&line).expect("parse record") {
            Record::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// Spec §7: `agent_start` makes the session `running`, and only `agent_settled` makes it `done`.
/// `agent_end` must not be treated as completion (T3). Red skeleton.
#[test]
#[ignore = "blocked by T3"]
fn prompt_to_agent_settled_yields_done_state() {
    let events = fixture_events("basic_run");
    assert!(events.iter().any(Event::is_settled));

    let mut state = SessionState::Idle;
    for event in &events {
        state = state_transition(state, event);
        match event {
            Event::AgentStart => assert_eq!(state, SessionState::Running),
            Event::AgentEnd { .. } => assert_eq!(
                state,
                SessionState::Running,
                "agent_end is not terminal, retries may follow"
            ),
            _ => {}
        }
    }
    assert_eq!(state, SessionState::Done);
}

/// Spec §5.4: a blocking `extension_ui_request` puts the session into `waiting_user`, and the
/// answer returns it to `running` (T12). Red skeleton.
#[test]
#[ignore = "blocked by T12"]
fn extension_ui_request_moves_to_waiting_user_and_back() {
    let request = read_lines(pi_fixture("ask_user"))
        .expect("read fixture")
        .into_iter()
        .find_map(|line| match parse_record(&line).expect("parse record") {
            Record::UiRequest(request) => Some(request),
            _ => None,
        })
        .expect("fixture contains an extension_ui_request");

    assert!(request.is_blocking());
    assert_eq!(request.timeout_ms(), Some(5000));
    assert_eq!(request.method, "confirm");

    let waiting = apply_ui_request(SessionState::Running, &request);
    assert_eq!(waiting, SessionState::WaitingUser);

    let response = ExtensionUiResponse::confirmed(&request.id, false);
    let running = apply_ui_response(waiting, &response);
    assert_eq!(running, SessionState::Running);
}

/// Spec §5.5 and UC-10: a provider quota error ends the run as `error` with a human-readable
/// reason (T3). Red skeleton.
#[test]
#[ignore = "blocked by T3"]
fn provider_quota_error_becomes_error_with_reason() {
    let events = fixture_events("quota_error");

    let reason = events
        .iter()
        .find_map(provider_error_reason)
        .expect("quota error reason");
    assert!(
        reason.to_lowercase().contains("insufficient balance"),
        "reason = {reason}"
    );

    let mut state = SessionState::Running;
    for event in &events {
        state = state_transition(state, event);
    }
    assert_eq!(state, SessionState::Error);
}
