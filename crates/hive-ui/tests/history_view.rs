use std::path::PathBuf;

use hive_core::{SessionId, SessionState, SessionSummary};
use hive_ui::history::HistoryView;

fn session(
    id: &str,
    project: &str,
    state: SessionState,
    title: &str,
    preset: &str,
    model: &str,
) -> SessionSummary {
    SessionSummary {
        id: SessionId::new(id),
        project_path: PathBuf::from(project),
        title: Some(title.to_owned()),
        preset: Some(preset.to_owned()),
        model: Some(model.to_owned()),
        thinking: Some("high".to_owned()),
        state,
        pi_session_id: Some(id.to_owned()),
        pi_session_file: Some(PathBuf::from(format!("/tmp/pi-sessions/{id}.jsonl"))),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: None,
    }
}

fn sample_sessions() -> Vec<SessionSummary> {
    vec![
        session(
            "s-1",
            "/work/hive",
            SessionState::Done,
            "Fix PVZ",
            "planner",
            "qwen/deepseek",
        ),
        session(
            "s-2",
            "/work/hive",
            SessionState::Running,
            "Add history",
            "coder",
            "qwen/deepseek",
        ),
        session(
            "s-3",
            "/work/salistica",
            SessionState::Done,
            "Fix PVZ",
            "planner",
            "glm/glm",
        ),
    ]
}

fn ids(view: &HistoryView) -> Vec<&str> {
    view.entries()
        .iter()
        .map(|entry| entry.id.as_str())
        .collect()
}

/// UC-7 / T11: project and state filters combine. Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn filters_by_project_and_state_combine() {
    let mut view = HistoryView::new(sample_sessions());
    assert_eq!(ids(&view), vec!["s-1", "s-2", "s-3"]);

    view.filter_by_project(Some("/work/hive"));
    assert_eq!(ids(&view), vec!["s-1", "s-2"]);

    view.filter_by_state(Some(SessionState::Done));
    assert_eq!(ids(&view), vec!["s-1"]);
}

/// UC-7 / T11: search narrows entries case-insensitively over title, preset, model and id.
/// Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn search_narrows_by_title_preset_model_and_id() {
    let sessions = sample_sessions();

    let mut view = HistoryView::new(sessions.clone());
    view.search("fix PVZ");
    assert_eq!(ids(&view), vec!["s-1", "s-3"]);

    let mut view = HistoryView::new(sessions.clone());
    view.search("CODER");
    assert_eq!(ids(&view), vec!["s-2"]);

    let mut view = HistoryView::new(sessions.clone());
    view.search("GLM/GLM");
    assert_eq!(ids(&view), vec!["s-3"]);

    let mut view = HistoryView::new(sessions.clone());
    view.search("S-2");
    assert_eq!(ids(&view), vec!["s-2"]);

    let mut view = HistoryView::new(sessions);
    view.filter_by_project(Some("/work/hive"));
    view.search("fix");
    assert_eq!(ids(&view), vec!["s-1"]);
}

/// UC-7 / T11: opening an entry returns its summary, including `pi_session_file` for resume.
/// Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn open_returns_summary_with_pi_session_file() {
    let view = HistoryView::new(sample_sessions());

    let opened = view.open("s-2").expect("s-2 in history");
    assert_eq!(opened.id, SessionId::new("s-2"));
    assert_eq!(
        opened.pi_session_file,
        Some(PathBuf::from("/tmp/pi-sessions/s-2.jsonl"))
    );
    assert!(view.open("missing").is_none());
}

/// T11 / spec §12: a search with no matches yields an empty list and empty-state text.
/// Red skeleton.
#[test]
#[ignore = "blocked by T11"]
fn missing_search_returns_empty_list_and_empty_text() {
    let mut view = HistoryView::new(sample_sessions());
    view.search("no-such-session");

    assert!(ids(&view).is_empty());
    assert!(!view.empty_text().is_empty());
}
