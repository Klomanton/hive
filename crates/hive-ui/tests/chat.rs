use hive_pi::{parse_record, Event, Record};
use hive_testkit::{pi_fixture, read_lines};
use hive_ui::chat::{ChatMessage, ChatModel};

fn fixture_events(name: &str) -> Vec<Event> {
    read_lines(pi_fixture(name))
        .expect("read fixture")
        .into_iter()
        .map(|line| match parse_record(&line).expect("parse record") {
            Record::Event(event) => event,
            other => panic!("expected event record, got {other:?}"),
        })
        .collect()
}

/// UC-2 and spec §5.3: a basic run ends with the authoritative assistant message. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn basic_run_shows_assistant_message() {
    let mut model = ChatModel::new();
    for event in fixture_events("basic_run") {
        model.apply_event(&event);
    }

    let messages = model.messages();
    assert!(messages.contains(&ChatMessage {
        role: "assistant".to_owned(),
        text: "Hello, world".to_owned(),
    }));
    assert!(messages.contains(&ChatMessage {
        role: "user".to_owned(),
        text: "Say hello".to_owned(),
    }));
    assert!(model.streaming_text().is_empty());
}

/// Spec §5.3: deltas accumulate live and `message_end` is authoritative. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn basic_run_accumulates_deltas_then_message_end_is_authoritative() {
    let mut model = ChatModel::new();
    let mut saw_delta = false;
    for event in fixture_events("basic_run") {
        let delta = event.text_delta().map(str::to_owned);
        model.apply_event(&event);
        if delta.is_some() {
            assert!(model.streaming_text().starts_with("Hello"));
            saw_delta = true;
        }
        if matches!(event, Event::MessageEnd { .. }) {
            assert!(model.streaming_text().is_empty());
        }
    }
    assert!(saw_delta);

    let messages = model.messages();
    let assistant = messages
        .iter()
        .find(|message| message.role == "assistant")
        .expect("assistant message");
    assert_eq!(assistant.text, "Hello, world");
}

/// Spec §5.3: slow stream deltas appear in order and streaming text clears after `message_end`.
/// Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn slow_stream_deltas_in_order_and_cleared_after_end() {
    let mut model = ChatModel::new();
    let mut deltas = Vec::new();
    for event in fixture_events("slow_stream") {
        if let Some(delta) = event.text_delta() {
            deltas.push(delta.to_owned());
        }
        model.apply_event(&event);
        if event.text_delta().is_some() {
            let expected = deltas.concat();
            assert_eq!(model.streaming_text(), expected.as_str());
        }
        if matches!(event, Event::MessageEnd { .. }) {
            assert!(model.streaming_text().is_empty());
        }
    }

    assert_eq!(
        deltas,
        vec![
            "slow ".to_owned(),
            "stream ".to_owned(),
            "delta ".to_owned(),
            "number ".to_owned(),
            "five".to_owned(),
        ]
    );
    let messages = model.messages();
    assert_eq!(
        messages.last().map(|message| message.text.as_str()),
        Some("slow stream delta number five")
    );
}

/// T9 acceptance: inline code in assistant text is preserved verbatim. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn inline_code_in_text_is_preserved_verbatim() {
    let mut model = ChatModel::new();
    for event in fixture_events("inline_code") {
        model.apply_event(&event);
    }

    let expected = ChatMessage {
        role: "assistant".to_owned(),
        text: "Run `cargo test --workspace` before pushing.".to_owned(),
    };
    assert!(model.messages().contains(&expected));
}

/// Spec §5.3: `tool_execution_start/end` creates and completes a tool card. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn tool_execution_creates_tool_card_with_summary_and_error_flag() {
    let mut model = ChatModel::new();
    let mut saw_running = false;
    for event in fixture_events("tool_run") {
        let is_start = matches!(event, Event::ToolExecutionStart { .. });
        let is_end = matches!(event, Event::ToolExecutionEnd { .. });
        model.apply_event(&event);

        if is_start {
            let card = model.tool_cards().first().expect("tool card after start");
            assert_eq!(card.call_id, "call-1");
            assert_eq!(card.name, "read_file");
            assert!(
                card.args_summary.contains("README.md"),
                "args summary = {}",
                card.args_summary
            );
            assert!(card.running);
            assert!(!card.is_error);
            saw_running = true;
        }
        if is_end {
            let card = model.tool_cards().first().expect("tool card after end");
            assert_eq!(card.call_id, "call-1");
            assert_eq!(card.name, "read_file");
            assert!(!card.running);
            assert!(card.is_error);
        }
    }
    assert!(saw_running);
}

/// Spec §5.3: `queue_update` updates the steering and follow-up counters. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn queue_update_reflects_steer_and_follow_up_counts() {
    let mut model = ChatModel::new();
    let mut counts = Vec::new();
    for event in fixture_events("queue_update") {
        model.apply_event(&event);
        if matches!(event, Event::QueueUpdate { .. }) {
            counts.push(model.queue_counts());
        }
    }

    assert_eq!(counts, vec![(1, 2), (0, 0)]);
}

/// Spec §5.3: `compaction_start/end` toggles the compaction indicator. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn compaction_start_and_end_toggle_compacting() {
    let mut model = ChatModel::new();
    for event in fixture_events("compaction_retry") {
        let is_start = matches!(event, Event::CompactionStart { .. });
        let is_end = matches!(event, Event::CompactionEnd { .. });
        model.apply_event(&event);

        if is_start {
            assert!(model.is_compacting());
        }
        if is_end {
            assert!(!model.is_compacting());
        }
    }
}

/// UC-2: model and thinking level selections are reflected by the model. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn model_and_thinking_level_reflect_state() {
    let mut model = ChatModel::new();
    model.set_model("qwen-token-plan-individual/deepseek-v4.1-flash-1017");
    assert_eq!(
        model.selected_model(),
        "qwen-token-plan-individual/deepseek-v4.1-flash-1017"
    );

    model.set_thinking_level("high");
    assert_eq!(model.thinking_level(), "high");
    model.apply_event(&Event::ThinkingLevelChanged {
        level: "medium".to_owned(),
    });
    assert_eq!(model.thinking_level(), "medium");
}

/// UC-2: `can_stop` is true only while a run is active. Red skeleton.
#[test]
#[ignore = "blocked by T9"]
fn can_stop_is_true_only_while_running() {
    let mut model = ChatModel::new();
    assert!(!model.can_stop());

    model.apply_event(&Event::AgentStart);
    assert!(model.can_stop());

    model.apply_event(&Event::AgentSettled { aborted: false });
    assert!(!model.can_stop());

    model.apply_event(&Event::AgentStart);
    assert!(model.can_stop());
    model.request_stop();
}
