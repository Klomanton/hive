use hive_pi::pipeline_inside::{PipelineRun, StepStatus};
use hive_pi::{parse_record, Event, Record};
use hive_testkit::{pi_fixture, read_lines};
use hive_ui::pipeline::{PipelineViewModel, VerdictHighlight};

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

/// T18 acceptance: the fixture with two `subagent` calls renders as a two-step stepper with
/// completed steps. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn pipeline_fixture_renders_two_step_stepper() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_inside"));
    let view = PipelineViewModel::from_run(&run);

    let entries = view.entries();
    assert_eq!(entries.len(), 2);
    assert!(!entries[0].label.is_empty());
    assert!(!entries[1].label.is_empty());
    assert_eq!(entries[0].status, StepStatus::Done);
    assert_eq!(entries[1].status, StepStatus::Done);
}

/// T18 acceptance: `VERDICT: APPROVE` highlights the verdict as success. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn approve_verdict_is_success() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_inside"));
    let view = PipelineViewModel::from_run(&run);

    assert_eq!(view.verdict_highlight(), Some(VerdictHighlight::Success));
    assert_eq!(view.verdict_label(), Some("APPROVE"));
}

/// UC-6 mode A and T18: `VERDICT: REQUEST_CHANGES` highlights the verdict as a warning.
/// Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn request_changes_verdict_is_warning() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_request_changes"));
    let view = PipelineViewModel::from_run(&run);

    assert_eq!(view.verdict_highlight(), Some(VerdictHighlight::Warning));
    assert_eq!(view.verdict_label(), Some("REQUEST_CHANGES"));
}

/// T18: before the reviewer reports a verdict there is nothing to highlight. Red skeleton.
#[test]
#[ignore = "blocked by T18"]
fn no_verdict_before_review() {
    let mut run = PipelineRun::new();
    run.apply_event(&Event::AgentStart);
    let view = PipelineViewModel::from_run(&run);

    assert_eq!(view.verdict_highlight(), None);
    assert_eq!(view.verdict_label(), None);
}
