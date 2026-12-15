use hive_pi::pipeline_inside::{extract_verdict, preset_args, PipelineRun, StepStatus, Verdict};
use hive_pi::{parse_record, Event, Record};
use hive_testkit::{pi_fixture, read_lines};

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

/// UC-6 mode A and T18: two `subagent` tool calls render as two completed steps, and the
/// reviewer message ends with `VERDICT: APPROVE`. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn pipeline_fixture_yields_two_done_steps_and_approve_verdict() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_inside"));

    assert_eq!(run.steps.len(), 2);
    for (index, step) in run.steps.iter().enumerate() {
        assert_eq!(step.index, index);
        assert_eq!(step.status, StepStatus::Done);
    }
    assert_eq!(run.steps[0].tool_call_id, "call-1");
    assert_eq!(run.steps[0].agent.as_deref(), Some("coder"));
    assert_eq!(run.steps[0].title.as_deref(), Some("Implement feature"));
    assert_eq!(run.steps[1].tool_call_id, "call-2");
    assert_eq!(run.steps[1].agent.as_deref(), Some("reviewer"));
    assert_eq!(run.steps[1].title.as_deref(), Some("Review changes"));
    assert_eq!(run.verdict, Some(Verdict::Approve));
}

/// UC-6 mode A and T18: the reviewer can request changes from the assistant's final message.
/// Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn request_changes_fixture_yields_request_changes_verdict() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_request_changes"));

    assert_eq!(run.steps.len(), 2);
    assert!(run.steps.iter().all(|step| step.status == StepStatus::Done));
    assert_eq!(run.verdict, Some(Verdict::RequestChanges));
}

/// Spec §5.3 and T18: a `subagent` call ending with `isError: true` marks its step failed.
/// Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn failed_subagent_tool_call_marks_step_failed() {
    let mut run = PipelineRun::new();
    run.apply_event(&Event::ToolExecutionStart {
        tool_call_id: "call-1".to_owned(),
        tool_name: "subagent".to_owned(),
        args: serde_json::json!({"agent": "coder", "title": "Implement feature"}),
    });
    assert_eq!(run.steps.len(), 1);
    assert_eq!(run.steps[0].status, StepStatus::Running);
    assert_eq!(run.steps[0].agent.as_deref(), Some("coder"));
    assert_eq!(run.steps[0].title.as_deref(), Some("Implement feature"));

    run.apply_event(&Event::ToolExecutionEnd {
        tool_call_id: "call-1".to_owned(),
        tool_name: "subagent".to_owned(),
        result: serde_json::json!({"error": "boom"}),
        is_error: true,
        duration_ms: Some(12),
    });
    assert_eq!(run.steps[0].status, StepStatus::Failed);
}

/// T18: verdict parsing tolerates case variations and trailing text after the verdict word.
/// Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn extract_verdict_handles_case_and_trailing_text() {
    assert_eq!(extract_verdict("VERDICT: APPROVE"), Some(Verdict::Approve));
    assert_eq!(
        extract_verdict("  verdict: approve  "),
        Some(Verdict::Approve)
    );
    assert_eq!(
        extract_verdict("VERDICT: APPROVE (all checks passed)"),
        Some(Verdict::Approve)
    );
    assert_eq!(
        extract_verdict("Verdict: request_changes"),
        Some(Verdict::RequestChanges)
    );
    assert_eq!(
        extract_verdict("review notes\nVERDICT: REQUEST_CHANGES - see comments"),
        Some(Verdict::RequestChanges)
    );
}

/// T18: when several verdict lines appear, the last recognized line wins. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn extract_verdict_last_line_wins() {
    let text = "VERDICT: REQUEST_CHANGES\nnotes\nVERDICT: APPROVE";
    assert_eq!(extract_verdict(text), Some(Verdict::Approve));
    let reversed = "VERDICT: APPROVE\nactually not yet\nVERDICT: REQUEST_CHANGES";
    assert_eq!(extract_verdict(reversed), Some(Verdict::RequestChanges));
}

/// T18: text without a verdict line has no verdict. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn extract_verdict_returns_none_without_verdict_line() {
    assert_eq!(extract_verdict(""), None);
    assert_eq!(extract_verdict("Review complete, looks good."), None);
    assert_eq!(extract_verdict("The verdict was not recorded."), None);
    assert_eq!(extract_verdict("VERDICT: MAYBE"), None);
}

/// Spec §5.1 and T18: known planner presets produce the `--preset <name>` argument pair.
/// Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn preset_args_for_known_presets() {
    assert_eq!(preset_args("planner"), vec!["--preset", "planner"]);
    assert_eq!(preset_args("planner-zai"), vec!["--preset", "planner-zai"]);
}
