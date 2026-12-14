use hive_testkit::FakePi;
use serde_json::{json, Value};

fn read_event_types(pi: &mut FakePi) -> Vec<String> {
    let mut types = Vec::new();
    loop {
        let record = pi.read_record().expect("record");
        let record_type = record
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let done = record_type == "agent_settled";
        types.push(record_type);
        if done {
            return types;
        }
    }
}

#[test]
fn get_state_answers_with_session_paths() {
    let mut pi = FakePi::spawn_named("echo_state").expect("spawn fake-pi");
    pi.send_command(&json!({"id": "s1", "type": "get_state"}))
        .expect("send");
    let response = pi.response_for("get_state").expect("response");

    assert_eq!(response["success"], true);
    assert_eq!(response["data"]["sessionId"], pi.session_id.as_str());
    assert_eq!(
        response["data"]["sessionFile"],
        pi.session_file.to_string_lossy().as_ref()
    );
    assert_eq!(response["data"]["isStreaming"], false);
    assert_eq!(response["data"]["pendingMessageCount"], 0);
}

#[test]
fn basic_run_emits_documented_event_sequence() {
    let mut pi = FakePi::spawn_named("basic_run").expect("spawn fake-pi");

    pi.send_command(&json!({"id": "s1", "type": "get_state"}))
        .expect("send get_state");
    let state = pi.response_for("get_state").expect("get_state response");
    assert_eq!(state["data"]["sessionName"], "basic run");

    pi.send_command(&json!({"id": "p1", "type": "prompt", "message": "Say hello"}))
        .expect("send prompt");
    let accepted = pi.response_for("prompt").expect("prompt response");
    assert_eq!(accepted["data"]["disposition"], "started");

    let types = read_event_types(&mut pi);
    assert_eq!(
        types,
        vec![
            "agent_start",
            "turn_start",
            "message_start",
            "message_start",
            "message_update",
            "message_update",
            "message_update",
            "message_end",
            "turn_end",
            "agent_end",
            "agent_settled",
        ]
    );
}

#[test]
fn basic_run_text_deltas_reconstruct_the_message() {
    let mut pi = FakePi::spawn_named("basic_run").expect("spawn fake-pi");
    pi.send_command(&json!({"id": "p1", "type": "prompt", "message": "Say hello"}))
        .expect("send prompt");
    pi.response_for("prompt").expect("prompt response");

    let mut deltas = String::new();
    loop {
        let record = pi.read_record().expect("record");
        if record["type"] == "message_update" {
            deltas.push_str(record["assistantMessageEvent"]["delta"].as_str().unwrap());
        }
        if record["type"] == "agent_settled" {
            break;
        }
    }
    assert_eq!(deltas, "Hello, world");
}

#[test]
fn ask_user_scenario_waits_for_the_ui_response() {
    let mut pi = FakePi::spawn_named("ask_user").expect("spawn fake-pi");
    pi.send_command(&json!({"id": "p1", "type": "prompt", "message": "Go"}))
        .expect("send prompt");
    pi.response_for("prompt").expect("prompt response");

    let mut request = None;
    while request.is_none() {
        let record = pi.read_record().expect("record");
        if record["type"] == "extension_ui_request" {
            request = Some(record);
        }
    }
    let request = request.expect("extension_ui_request");
    assert_eq!(request["method"], "confirm");
    assert_eq!(request["id"], "ui-1");

    pi.send_command(&json!({
        "type": "extension_ui_response",
        "id": request["id"],
        "confirmed": false
    }))
    .expect("send ui response");

    let types = read_event_types(&mut pi);
    assert_eq!(types.last().map(String::as_str), Some("agent_settled"));
    assert!(types.contains(&"message_end".to_owned()));
}

#[test]
fn crash_scenario_exits_with_code_three() {
    let mut pi = FakePi::spawn_named("crash").expect("spawn fake-pi");
    pi.send_command(&json!({"id": "p1", "type": "prompt", "message": "Go"}))
        .expect("send prompt");
    pi.response_for("prompt").expect("prompt response");

    // Do not close stdin here: the scenario player terminates the process itself.
    let status = pi.child.wait().expect("wait");
    assert_eq!(status.code(), Some(3));
}

#[test]
fn command_surface_answers_all_documented_commands() {
    let mut pi = FakePi::spawn_named("basic_run").expect("spawn fake-pi");
    for (id, command) in [
        (json!("1"), json!({"type": "get_messages"})),
        (json!("2"), json!({"type": "get_session_stats"})),
        (json!("3"), json!({"type": "get_available_models"})),
        (
            json!("4"),
            json!({"type": "set_model", "provider": "fake", "modelId": "fake-model"}),
        ),
        (
            json!("5"),
            json!({"type": "set_thinking_level", "level": "high"}),
        ),
        (json!("6"), json!({"type": "set_session_name", "name": "x"})),
        (json!("7"), json!({"type": "steer", "message": "stop"})),
        (json!("8"), json!({"type": "follow_up", "message": "later"})),
        (json!("9"), json!({"type": "abort"})),
    ] {
        let mut record = command;
        record["id"] = id;
        let name = record["type"].as_str().unwrap().to_owned();
        pi.send_command(&record).expect("send command");
        let response = pi.response_for(&name).expect("response");
        assert_eq!(response["success"], true, "command {name}");
    }
}
