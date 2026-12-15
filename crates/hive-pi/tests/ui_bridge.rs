use hive_core::config::UiPolicy;
use hive_core::SessionState;
use hive_pi::ui::{ExtensionUiRequest, ExtensionUiResponse};
use hive_pi::ui_bridge::{
    blocking_methods, is_trusted_method, safe_log_line, SubmitOutcome, UiBridge,
};
use serde_json::json;

fn request(id: &str, method: &str, payload: serde_json::Value) -> ExtensionUiRequest {
    let mut request = ExtensionUiRequest::new(id, method);
    if let serde_json::Value::Object(map) = payload {
        request.payload = map;
    }
    request
}

fn dialog(id: &str, method: &str) -> ExtensionUiRequest {
    request(
        id,
        method,
        json!({"title": format!("title {id}"), "message": format!("message {id}")}),
    )
}

/// Spec §5.4: several requests form a FIFO queue; the first is shown, answering it reveals the
/// next, and answering an unknown id is rejected (T12).
#[test]
#[ignore = "blocked by T12"]
fn fifo_queue_shows_head_and_rejects_unknown_answer() {
    let mut bridge = UiBridge::new();
    let first = dialog("ui-1", "confirm");
    let second = dialog("ui-2", "select");

    assert_eq!(
        bridge.submit(first, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );
    assert_eq!(
        bridge.submit(second, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );
    assert_eq!(bridge.pending_len(), 2);
    assert_eq!(
        bridge.pending().map(|p| p.request.id.as_str()),
        Some("ui-1")
    );
    assert!(bridge.contains("ui-1"));
    assert!(bridge.contains("ui-2"));

    assert!(bridge.answer("ui-1", ExtensionUiResponse::confirmed("ui-1", false)));
    assert_eq!(
        bridge.pending().map(|p| p.request.id.as_str()),
        Some("ui-2")
    );
    assert_eq!(bridge.pending_len(), 1);
    assert!(!bridge.contains("ui-1"));
    assert!(!bridge.answer(
        "ui-missing",
        ExtensionUiResponse::confirmed("ui-missing", false)
    ));
}

/// Spec §5.4: the request timeout expires only due requests and answers them `cancelled` (T12).
#[test]
#[ignore = "blocked by T12"]
fn expire_before_deadline_keeps_requests_and_after_deadline_cancels_due_ones() {
    let mut bridge = UiBridge::new();
    let first = request(
        "ui-first",
        "confirm",
        json!({"title": "First", "timeout": 1_000}),
    );
    let second = request(
        "ui-second",
        "input",
        json!({"title": "Second", "timeout": 5_000}),
    );

    assert_eq!(
        bridge.submit(first, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );
    assert_eq!(
        bridge.submit(second, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );

    assert!(bridge.expire(1_999).is_empty());
    assert_eq!(bridge.pending_len(), 2);

    let expired = bridge.expire(2_000);
    assert_eq!(expired, vec![ExtensionUiResponse::cancelled("ui-first")]);
    assert_eq!(bridge.pending_len(), 1);
    assert_eq!(
        bridge.pending().map(|p| p.request.id.as_str()),
        Some("ui-second")
    );

    // The second request's deadline is 6000, so it expires on its own later.
    assert_eq!(
        bridge.expire(6_000),
        vec![ExtensionUiResponse::cancelled("ui-second")]
    );
    assert_eq!(bridge.pending_len(), 0);
}

/// Spec §5.4: a request without a timeout never expires (T12).
#[test]
#[ignore = "blocked by T12"]
fn request_without_timeout_never_expires() {
    let mut bridge = UiBridge::new();
    let request = request("ui-notimeout", "confirm", json!({"title": "Wait forever"}));
    assert_eq!(
        bridge.submit(request, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );

    assert!(bridge.expire(u64::MAX).is_empty());
    assert_eq!(bridge.pending_len(), 1);
    assert_eq!(
        bridge.pending().map(|p| p.request.id.as_str()),
        Some("ui-notimeout")
    );
}

/// Spec §5.4: fire-and-forget methods never enter the queue and never make the session wait (T12).
#[test]
#[ignore = "blocked by T12"]
fn fire_and_forget_methods_never_queue_or_wait_for_user() {
    let mut bridge = UiBridge::new();
    for (index, method) in ["notify", "setStatus", "setTitle", "set_editor_text"]
        .into_iter()
        .enumerate()
    {
        let outcome = bridge.submit(
            request(&format!("ui-ff-{index}"), method, json!({"title": "x"})),
            1_000,
            UiPolicy::Ask,
        );
        assert_eq!(outcome, SubmitOutcome::FireAndForget, "method {method}");
        assert_eq!(bridge.pending_len(), 0, "method {method}");
        assert_eq!(bridge.state(SessionState::Running), SessionState::Running);
    }
}

/// Spec §5.4: all four dialog methods queue and move the session to `waiting_user` (T12).
#[test]
#[ignore = "blocked by T12"]
fn all_dialog_methods_queue_and_map_to_waiting_user() {
    assert_eq!(blocking_methods(), ["select", "confirm", "input", "editor"]);

    let mut bridge = UiBridge::new();
    for method in ["select", "confirm", "input", "editor"] {
        let request = dialog(&format!("ui-{method}"), method);
        assert_eq!(
            bridge.submit(request, 1_000, UiPolicy::Ask),
            SubmitOutcome::Dialog,
            "method {method}"
        );
        assert_eq!(bridge.pending_len(), 1, "method {method}");
        assert_eq!(
            bridge.state(SessionState::Running),
            SessionState::WaitingUser
        );
        let id = format!("ui-{method}");
        assert!(bridge.answer(&id, ExtensionUiResponse::cancelled(&id)));
    }
    assert_eq!(bridge.state(SessionState::Running), SessionState::Running);
}

/// Spec §5.4: `ui_policy = auto-trust-safe` only trusts notify/setStatus/setTitle and never
/// auto-answers an untrusted dialog (T12).
#[test]
#[ignore = "blocked by T12"]
fn auto_trust_safe_does_not_auto_answer_untrusted_dialogs() {
    assert!(is_trusted_method("notify"));
    assert!(is_trusted_method("setStatus"));
    assert!(is_trusted_method("setTitle"));
    assert!(!is_trusted_method("set_editor_text"));
    assert!(!is_trusted_method("confirm"));

    let mut bridge = UiBridge::new();
    let trusted = bridge.submit(
        request("ui-notify", "notify", json!({"message": "hi"})),
        1_000,
        UiPolicy::AutoTrustSafe,
    );
    assert_eq!(trusted, SubmitOutcome::AutoAcknowledged);
    assert_eq!(bridge.pending_len(), 0);

    let untrusted = dialog("ui-confirm", "confirm");
    assert_eq!(
        bridge.submit(untrusted, 1_000, UiPolicy::AutoTrustSafe),
        SubmitOutcome::Dialog
    );
    assert_eq!(bridge.pending_len(), 1);
    assert_eq!(
        bridge.state(SessionState::Running),
        SessionState::WaitingUser
    );
}

/// Spec §5.4 and §7: base state is preserved while the queue is empty (T12).
#[test]
#[ignore = "blocked by T12"]
fn state_is_waiting_user_iff_queue_non_empty() {
    let mut bridge = UiBridge::new();
    assert_eq!(bridge.state(SessionState::Running), SessionState::Running);
    assert_eq!(bridge.state(SessionState::Idle), SessionState::Idle);

    let request = dialog("ui-1", "input");
    assert_eq!(
        bridge.submit(request, 1_000, UiPolicy::Ask),
        SubmitOutcome::Dialog
    );
    assert_eq!(
        bridge.state(SessionState::Running),
        SessionState::WaitingUser
    );

    assert!(bridge.answer("ui-1", ExtensionUiResponse::value("ui-1", "yes")));
    assert_eq!(bridge.state(SessionState::Running), SessionState::Running);
}

/// Spec §5.4 and §13: info logs only contain id, method and payload field names, never text (T12).
#[test]
#[ignore = "blocked by T12"]
fn safe_log_line_hides_request_content() {
    let request = request(
        "ui-secret-id",
        "select",
        json!({
            "title": "TOP SECRET TITLE",
            "message": "TOP SECRET MESSAGE",
            "options": ["SECRET OPTION A", "SECRET OPTION B"],
            "value": "SECRET VALUE",
        }),
    );

    let line = safe_log_line(&request);
    assert!(line.contains("ui-secret-id"), "line = {line}");
    assert!(line.contains("select"), "line = {line}");
    assert!(line.contains("title"), "line = {line}");
    assert!(line.contains("message"), "line = {line}");
    assert!(line.contains("options"), "line = {line}");
    for secret in [
        "TOP SECRET TITLE",
        "TOP SECRET MESSAGE",
        "SECRET OPTION A",
        "SECRET OPTION B",
        "SECRET VALUE",
    ] {
        assert!(!line.contains(secret), "line leaked `{secret}`: {line}");
    }
}
