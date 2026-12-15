use std::path::PathBuf;

use hive_core::{Project, SessionId, SessionState, SessionSummary};
use hive_store::{SessionFilter, Store};

fn add_project(store: &Store, path: &str) {
    store
        .upsert_project(&Project {
            path: PathBuf::from(path),
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            added_at: 1_765_000_000,
            last_used_at: None,
        })
        .expect("insert project");
}

fn session(id: &str, project: &str, state: SessionState, updated_at: i64) -> SessionSummary {
    SessionSummary {
        id: SessionId::new(id),
        project_path: PathBuf::from(project),
        title: Some(format!("Session {id}")),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state,
        pi_session_id: Some(id.to_owned()),
        pi_session_file: Some(PathBuf::from(format!("/tmp/pi-sessions/{id}.jsonl"))),
        created_at: 1_765_000_000,
        updated_at,
        ended_at: None,
        last_error: None,
    }
}

fn ids(sessions: &[SessionSummary]) -> Vec<&str> {
    sessions.iter().map(|s| s.id.as_str()).collect()
}

/// T11 / spec §8.2: session history rows support project/state filters, limit, deterministic
/// ordering, duplicate rejection, resume lookup by `pi_session_file`, state updates and delete.
#[test]
fn history_filters_ordering_round_trip_and_duplicates() {
    let store = Store::open_in_memory().expect("open store");
    add_project(&store, "/home/user/work/hive");
    add_project(&store, "/home/user/work/salistica");

    let mut s1 = session("s-1", "/home/user/work/hive", SessionState::Done, 100);
    s1.ended_at = Some(150);
    s1.last_error = Some("provider error: insufficient balance".to_owned());
    let s2 = session(
        "s-2",
        "/home/user/work/salistica",
        SessionState::Running,
        300,
    );
    let s3 = session("s-3", "/home/user/work/hive", SessionState::Error, 200);
    for s in [&s1, &s2, &s3] {
        store.insert_session(s).expect("insert session");
    }

    // Newest first by updated_at.
    let all = store
        .sessions(&SessionFilter::default())
        .expect("all sessions");
    assert_eq!(ids(&all), vec!["s-2", "s-3", "s-1"]);

    // Project filter.
    let by_project = store
        .sessions(&SessionFilter {
            project: Some("/home/user/work/hive".to_owned()),
            ..SessionFilter::default()
        })
        .expect("by project");
    assert_eq!(ids(&by_project), vec!["s-3", "s-1"]);

    // State filter.
    let by_state = store
        .sessions(&SessionFilter {
            state: Some(SessionState::Error),
            ..SessionFilter::default()
        })
        .expect("by state");
    assert_eq!(ids(&by_state), vec!["s-3"]);

    // Limit applies after ordering.
    let limited = store
        .sessions(&SessionFilter {
            limit: Some(2),
            ..SessionFilter::default()
        })
        .expect("limited");
    assert_eq!(ids(&limited), vec!["s-2", "s-3"]);

    // Round-trip of pi_session_file and last_error.
    let loaded = store.session(&s1.id).expect("get").expect("exists");
    assert_eq!(loaded, s1);
    assert_eq!(
        loaded.pi_session_file,
        Some(PathBuf::from("/tmp/pi-sessions/s-1.jsonl"))
    );
    assert_eq!(
        loaded.last_error.as_deref(),
        Some("provider error: insufficient balance")
    );

    // Primary key prevents duplicate history rows.
    assert!(store.insert_session(&s1).is_err());
    assert_eq!(
        store
            .sessions(&SessionFilter::default())
            .expect("all sessions")
            .len(),
        3
    );

    // Resume lookup by pi_session_file.
    let target_file = PathBuf::from("/tmp/pi-sessions/s-2.jsonl");
    let resumed = store
        .sessions(&SessionFilter::default())
        .expect("all sessions")
        .into_iter()
        .find(|summary| summary.pi_session_file.as_deref() == Some(target_file.as_path()))
        .expect("session with matching pi_session_file");
    assert_eq!(resumed.id, s2.id);

    // State transition persists state and updated_at.
    store
        .update_session_state(&s1.id, SessionState::Stopped, 400)
        .expect("update state");
    let updated = store.session(&s1.id).expect("get").expect("exists");
    assert_eq!(updated.state, SessionState::Stopped);
    assert_eq!(updated.updated_at, 400);
    let reordered = store.sessions(&SessionFilter::default()).expect("all");
    assert_eq!(ids(&reordered), vec!["s-1", "s-2", "s-3"]);

    // Delete removes the row.
    assert!(store.delete_session(&s2.id).expect("delete"));
    assert!(!store.delete_session(&s2.id).expect("delete again"));
    assert!(store.session(&s2.id).expect("get").is_none());
    assert_eq!(
        store
            .sessions(&SessionFilter::default())
            .expect("all")
            .len(),
        2
    );
}

/// Spec §8.2 / T11: sessions with equal `updated_at` are ordered by `id`.
#[test]
fn sessions_with_equal_updated_at_order_by_id() {
    let store = Store::open_in_memory().expect("open store");
    add_project(&store, "/home/user/work/hive");

    let later_id = session("s-b", "/home/user/work/hive", SessionState::Done, 100);
    let earlier_id = session("s-a", "/home/user/work/hive", SessionState::Done, 100);
    store.insert_session(&later_id).expect("insert s-b");
    store.insert_session(&earlier_id).expect("insert s-a");

    let all = store.sessions(&SessionFilter::default()).expect("all");
    assert_eq!(ids(&all), vec!["s-a", "s-b"]);
}
