use std::path::PathBuf;

use hive_core::SessionState;
use hive_pi::{
    provider_error_reason, state_transition, Command, Event, PiClient, Record, SpawnOptions,
};
use hive_testkit::{binary_path, scenario_path};

fn client_for(scenario: &str) -> (PiClient, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let options = SpawnOptions {
        binary: binary_path().expect("fake-pi binary"),
        cwd: dir.path().to_path_buf(),
        extra_args: vec![
            "--scenario".to_owned(),
            scenario_path(scenario).to_string_lossy().into_owned(),
        ],
        ..SpawnOptions::default()
    };
    let client = PiClient::spawn(&options).expect("spawn fake-pi");
    (client, dir)
}

/// T3: prompt → stream of events → get_state against fake-pi (spec §5.2–5.3).
#[test]
fn prompt_streams_events_and_get_state_answers() {
    let (mut client, _dir) = client_for("basic_run");

    let state = client.request(Command::GetState).expect("get_state");
    assert_eq!(state["sessionId"], "fake-session-id");
    assert_eq!(state["isStreaming"], false);

    let response = client
        .request(Command::prompt("Say hello"))
        .expect("prompt");
    assert_eq!(response["disposition"], "started");

    let mut state_now = SessionState::Running;
    let mut text = String::new();
    let mut saw_agent_end = false;
    loop {
        let event = client.next_event().expect("event").expect("event");
        state_now = state_transition(state_now, &event);
        if let Some(delta) = event.text_delta() {
            text.push_str(delta);
        }
        if matches!(event, Event::AgentEnd { .. }) {
            saw_agent_end = true;
            assert_eq!(
                state_now,
                SessionState::Running,
                "agent_end is not terminal"
            );
        }
        if event.is_settled() {
            break;
        }
    }
    assert!(saw_agent_end);
    assert_eq!(text, "Hello, world");
    assert_eq!(state_now, SessionState::Done);

    let state = client
        .request(Command::GetState)
        .expect("get_state after run");
    assert_eq!(state["isStreaming"], false);

    let status = client.shutdown().expect("shutdown");
    assert!(status.success(), "fake-pi exit: {status}");
}

/// T3: responses are correlated by `id`; nothing is lost when events interleave.
#[test]
fn responses_are_correlated_by_id() {
    let (mut client, _dir) = client_for("echo_state");

    client.send(&Command::GetState, "custom-id").expect("send");
    let record = client.read_record().expect("record").expect("record");
    match record {
        Record::Response(response) => {
            assert_eq!(response.id.as_deref(), Some("custom-id"));
            assert!(response.success);
            assert_eq!(response.command, "get_state");
        }
        other => panic!("expected response, got {other:?}"),
    }

    // Two consecutive requests each get their own response.
    let first = client.request(Command::GetState).expect("first");
    let second = client.request(Command::GetAvailableModels).expect("second");
    assert!(first.get("sessionId").is_some());
    assert!(second.get("models").is_some());
}

/// T3: provider quota error surfaces as a human-readable reason and a final `error` state.
#[test]
fn provider_error_is_reported_with_reason() {
    let (mut client, _dir) = client_for("quota_error");
    client.request(Command::prompt("hello")).expect("prompt");

    let mut state = SessionState::Running;
    let mut reason = None;
    loop {
        let event = client.next_event().expect("event").expect("event");
        if reason.is_none() {
            reason = provider_error_reason(&event);
        }
        state = state_transition(state, &event);
        if event.is_settled() {
            break;
        }
    }
    let reason = reason.expect("provider error reason");
    assert!(
        reason.to_lowercase().contains("insufficient balance"),
        "reason = {reason}"
    );
    assert_eq!(state, SessionState::Error);
}

/// T3: a crashed pi closes stdout; the client reports the stream ending instead of hanging.
#[test]
fn crash_ends_the_stream() {
    let (mut client, _dir) = client_for("crash");
    client.request(Command::prompt("boom")).expect("prompt");

    let mut state = SessionState::Running;
    while let Some(event) = client.next_event().expect("event") {
        state = state_transition(state, &event);
    }
    assert_eq!(state, SessionState::Running);
    assert!(
        client.request(Command::GetState).is_err(),
        "dead process must fail the request"
    );
    // The child may need a moment to be reaped after stdout closed.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let status = loop {
        if let Some(status) = client.try_wait().expect("try_wait") {
            break status;
        }
        assert!(std::time::Instant::now() < deadline, "fake-pi did not exit");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(3));
}

/// T3 / spec §5.1: the spawned command line carries the documented flags.
#[test]
fn spawn_arguments_follow_spec() {
    let options = SpawnOptions {
        binary: PathBuf::from("pi"),
        session_id: Some("sess-1".to_owned()),
        name: Some("hive · test".to_owned()),
        model: Some("provider/model".to_owned()),
        thinking: Some("high".to_owned()),
        preset: Some("planner".to_owned()),
        session_dir: Some(PathBuf::from("/tmp/sessions")),
        extra_args: vec!["--verbose".to_owned()],
        ..SpawnOptions::default()
    };
    assert_eq!(
        options.args(),
        [
            "--mode",
            "rpc",
            "--session-id",
            "sess-1",
            "--name",
            "hive · test",
            "--model",
            "provider/model",
            "--thinking",
            "high",
            "--preset",
            "planner",
            "--session-dir",
            "/tmp/sessions",
            "--verbose",
        ]
    );

    let resume = SpawnOptions {
        binary: PathBuf::from("pi"),
        session_id: Some("sess-1".to_owned()),
        session_file: Some(PathBuf::from("/tmp/sessions/s.jsonl")),
        ..SpawnOptions::default()
    };
    let args = resume.args();
    assert!(args
        .windows(2)
        .any(|w| w == ["--session", "/tmp/sessions/s.jsonl"]));
    assert!(!args.iter().any(|arg| arg == "--session-id"));
}

#[test]
fn steer_follow_up_and_abort_commands_and_clean_shutdown() {
    let (mut client, _dir) = client_for("basic_run");

    let steer = client
        .request(Command::Steer {
            message: "focus on tests".to_owned(),
            images: None,
        })
        .expect("steer");
    assert_eq!(steer["disposition"], "queued");

    let follow_up = client
        .request(Command::FollowUp {
            message: "then summarize".to_owned(),
            images: None,
        })
        .expect("follow_up");
    assert_eq!(follow_up["disposition"], "queued");

    let abort = client.request(Command::Abort).expect("abort");
    assert!(abort.is_null(), "abort has no data, got {abort}");

    let status = client.shutdown().expect("shutdown");
    assert!(status.success(), "fake-pi exit: {status}");
}

#[test]
fn model_thinking_and_metadata_commands() {
    let (mut client, _dir) = client_for("basic_run");

    let model = client
        .request(Command::set_model("test-provider", "test-model"))
        .expect("set_model");
    assert_eq!(model["provider"], "test-provider");
    assert_eq!(model["id"], "test-model");

    client
        .request(Command::set_thinking_level("low"))
        .expect("set_thinking_level");

    let new_session = client.request(Command::NewSession).expect("new_session");
    assert_eq!(new_session["cancelled"], false);

    let messages = client.request(Command::GetMessages).expect("get_messages");
    assert!(messages["messages"].is_array(), "messages = {messages}");

    let stats = client
        .request(Command::GetSessionStats)
        .expect("get_session_stats");
    assert_eq!(stats["sessionId"], "fake-session-id");
    assert!(stats["sessionFile"].as_str().is_some(), "stats = {stats}");

    let models = client
        .request(Command::GetAvailableModels)
        .expect("get_available_models");
    assert!(models["models"].is_array(), "models = {models}");

    let status = client.shutdown().expect("shutdown");
    assert!(status.success(), "fake-pi exit: {status}");
}

#[test]
fn scenario_messages_models_and_stats_are_returned() {
    use serde_json::json;

    let dir = tempfile::tempdir().expect("tempdir");
    let scenario_path = dir.path().join("metadata.json");
    let messages = json!([
        {
            "role": "assistant",
            "content": [{"type": "text", "text": "Hello from scenario"}],
            "timestamp": 1765000000000i64
        }
    ]);
    let models = json!([{"id": "test-model", "provider": "test-provider"}]);
    std::fs::write(
        &scenario_path,
        serde_json::to_string_pretty(&json!({
            "name": "metadata",
            "messages": messages,
            "models": models,
            "stats": {"totalTokens": 42},
            "prompt": []
        }))
        .expect("serialize scenario"),
    )
    .expect("write scenario");

    let options = SpawnOptions {
        binary: binary_path().expect("fake-pi binary"),
        cwd: dir.path().to_path_buf(),
        extra_args: vec![
            "--scenario".to_owned(),
            scenario_path.to_string_lossy().into_owned(),
        ],
        ..SpawnOptions::default()
    };
    let mut client = PiClient::spawn(&options).expect("spawn fake-pi");

    let actual_messages = client.request(Command::GetMessages).expect("get_messages");
    assert_eq!(actual_messages["messages"], messages);

    let actual_models = client
        .request(Command::GetAvailableModels)
        .expect("get_available_models");
    assert_eq!(actual_models["models"], models);

    let actual_stats = client
        .request(Command::GetSessionStats)
        .expect("get_session_stats");
    assert_eq!(actual_stats["totalTokens"], 42);
    assert_eq!(actual_stats["sessionId"], "fake-session-id");
    assert!(actual_stats["sessionFile"].as_str().is_some());

    let status = client.shutdown().expect("shutdown");
    assert!(status.success(), "fake-pi exit: {status}");
}
