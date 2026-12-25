//! Pipeline stepper and verdict banner headless rendering (T18, spec §12).

use hive_pi::pipeline_inside::PipelineRun;
use hive_pi::{parse_record, Event, Record};
use hive_testkit::{pi_fixture, read_lines};
use hive_ui::i18n;
use hive_ui::pipeline::PipelineViewModel;
use hive_ui::views::pipeline as pipeline_view;
use iced::advanced::widget::Tree;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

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

/// Spec §12: every pipeline UI string is English in v1 (Russian arrives only in v1.7).
#[test]
fn pipeline_page_strings_are_english() {
    let strings = [
        i18n::PIPELINE_TITLE,
        i18n::PIPELINE_VERDICT_TITLE,
        i18n::PIPELINE_VERDICT_APPROVE,
        i18n::PIPELINE_VERDICT_REQUEST_CHANGES,
        i18n::PIPELINE_STEP_PENDING,
        i18n::PIPELINE_STEP_RUNNING,
        i18n::PIPELINE_STEP_DONE,
        i18n::PIPELINE_STEP_FAILED,
        i18n::PIPELINE_STEP_FALLBACK_PREFIX,
    ];
    for value in strings {
        assert!(
            !value.trim().is_empty(),
            "pipeline UI string must not be empty"
        );
        assert!(
            !value
                .chars()
                .any(|ch| ('\u{0400}'..='\u{04FF}').contains(&ch)),
            "v1 UI string must be English: {value:?}"
        );
        assert!(
            value.is_ascii(),
            "v1 pipeline UI string must be English: {value:?}"
        );
    }
}

/// T18: the pipeline view renders the approval fixture headlessly without panicking.
#[test]
fn pipeline_view_renders_fixture_headlessly() {
    let run = PipelineRun::from_events(&fixture_events("pipeline_inside"));
    let view_model = PipelineViewModel::from_run(&run);
    let element = pipeline_view::view(&view_model);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);

    let changes_run = PipelineRun::from_events(&fixture_events("pipeline_request_changes"));
    let changes_model = PipelineViewModel::from_run(&changes_run);
    let changes_element = pipeline_view::view(&changes_model);
    let changes_tree = Tree::new(&changes_element);
    assert!(count_nodes(&changes_tree) > 0);
    assert_ne!(
        view_model.verdict_label(),
        changes_model.verdict_label(),
        "approval and request-changes banners must differ"
    );
}

/// T18: an empty pipeline run renders gracefully with only the header.
#[test]
fn pipeline_view_renders_empty_run() {
    let view_model = PipelineViewModel::from_run(&PipelineRun::new());
    let element = pipeline_view::view(&view_model);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}
