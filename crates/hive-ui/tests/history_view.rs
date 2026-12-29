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
fn missing_search_returns_empty_list_and_empty_text() {
    let mut view = HistoryView::new(sample_sessions());
    view.search("no-such-session");

    assert!(ids(&view).is_empty());
    assert!(!view.empty_text().is_empty());
}

/// Upserting an existing session replaces its fields in place without duplicating the row.
#[test]
fn upsert_replaces_existing_entry_without_duplicate() {
    let mut view = HistoryView::new(sample_sessions());
    let mut updated = session(
        "s-2",
        "/work/hive",
        SessionState::Running,
        "Generated title",
        "coder",
        "qwen/deepseek",
    );
    updated.updated_at = 1_765_000_200;
    view.upsert(updated);

    assert_eq!(view.sessions().len(), 3);
    assert_eq!(ids(&view), vec!["s-2", "s-1", "s-3"]);
    let matches: Vec<_> = view
        .entries()
        .iter()
        .filter(|entry| entry.id.as_str() == "s-2")
        .collect();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].title.as_deref(), Some("Generated title"));
}

/// Upserting a new matching session adds it while keeping active filters and search.
#[test]
fn upsert_inserts_matching_entry_and_preserves_filters_and_search() {
    let mut view = HistoryView::new(sample_sessions());
    view.filter_by_project(Some("/work/hive"));
    view.filter_by_state(Some(SessionState::Done));
    view.search("fix");
    assert_eq!(ids(&view), vec!["s-1"]);

    let mut matching = session(
        "s-4",
        "/work/hive",
        SessionState::Done,
        "Fix another PVZ bug",
        "planner",
        "qwen/deepseek",
    );
    matching.updated_at = 1_765_000_300;
    view.upsert(matching);
    assert_eq!(ids(&view), vec!["s-4", "s-1"]);

    let mut other_project = session(
        "s-5",
        "/work/salistica",
        SessionState::Done,
        "Fix PVZ elsewhere",
        "planner",
        "glm/glm",
    );
    other_project.updated_at = 1_765_000_400;
    view.upsert(other_project);
    assert_eq!(ids(&view), vec!["s-4", "s-1"]);
    assert_eq!(view.sessions().len(), 5);
    assert_eq!(view.project_filter(), Some("/work/hive"));
    assert_eq!(view.state_filter(), Some(SessionState::Done));
    assert_eq!(view.search_query(), "fix");
}

/// Entries keep the store order `updated_at DESC, id ASC` after upserts.
#[test]
fn upsert_orders_entries_by_updated_at_desc_then_id() {
    let mut first = session("b", "/work/hive", SessionState::Done, "B", "coder", "m");
    first.updated_at = 300;
    let mut second = session("a", "/work/hive", SessionState::Done, "A", "coder", "m");
    second.updated_at = 300;
    let mut third = session("c", "/work/hive", SessionState::Done, "C", "coder", "m");
    third.updated_at = 200;

    let mut view = HistoryView::new(vec![first, second, third]);
    assert_eq!(ids(&view), vec!["a", "b", "c"]);

    let mut promoted = session("c", "/work/hive", SessionState::Done, "C2", "coder", "m");
    promoted.updated_at = 400;
    view.upsert(promoted);
    assert_eq!(ids(&view), vec!["c", "a", "b"]);

    let mut added = session("aa", "/work/hive", SessionState::Done, "AA", "coder", "m");
    added.updated_at = 400;
    view.upsert(added);
    assert_eq!(ids(&view), vec!["aa", "c", "a", "b"]);
}
