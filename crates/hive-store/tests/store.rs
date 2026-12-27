use std::path::PathBuf;

use hive_core::{Project, SessionId, SessionState, SessionSummary};
use hive_store::{open, NewTrackerWrite, SessionFilter, Store, TrackerWriteStatus, SCHEMA_VERSION};
use serde_json::json;

fn temp_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(dir.path().join("hive.db")).expect("open store");
    (dir, store)
}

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

fn session(id: &str, project: &str, state: SessionState) -> SessionSummary {
    SessionSummary {
        id: SessionId::new(id),
        project_path: PathBuf::from(project),
        title: Some("Fix PVZ".to_owned()),
        preset: Some("planner".to_owned()),
        model: Some("qwen/deepseek".to_owned()),
        thinking: Some("high".to_owned()),
        state,
        pi_session_id: Some(id.to_owned()),
        pi_session_file: Some(PathBuf::from(format!("/tmp/{id}.jsonl"))),
        created_at: 1_765_000_000,
        updated_at: 1_765_000_100,
        ended_at: None,
        last_error: None,
    }
}

#[test]
fn migrations_run_twice_idempotently() {
    let (_dir, mut store) = temp_store();
    assert_eq!(store.user_version().expect("version"), SCHEMA_VERSION);

    store.migrate().expect("second migrate");
    store.migrate().expect("third migrate");
    assert_eq!(
        store.user_version().expect("version after re-run"),
        SCHEMA_VERSION
    );

    // Schema is usable after repeated migrations.
    add_project(&store, "/home/user/work/hive");
    assert_eq!(store.projects().expect("projects").len(), 1);
}

#[test]
fn wal_is_enabled() {
    let (_dir, store) = temp_store();
    let mode = store.journal_mode().expect("journal mode");
    assert_eq!(mode.to_ascii_lowercase(), "wal");
}

#[test]
fn projects_crud() {
    let (_dir, store) = temp_store();
    add_project(&store, "/home/user/work/hive");
    add_project(&store, "/home/user/work/salistica");
    assert_eq!(store.projects().expect("list").len(), 2);

    let project = store
        .project("/home/user/work/hive")
        .expect("get")
        .expect("exists");
    assert_eq!(project.name, "hive");
    assert_eq!(project.last_used_at, None);

    store
        .touch_project("/home/user/work/hive", 1_765_000_200)
        .expect("touch");
    let project = store
        .project("/home/user/work/hive")
        .expect("get")
        .expect("exists");
    assert_eq!(project.last_used_at, Some(1_765_000_200));

    assert!(store
        .remove_project("/home/user/work/salistica")
        .expect("remove"));
    assert!(!store.remove_project("/nope").expect("remove missing"));
    assert_eq!(store.projects().expect("list").len(), 1);
}

#[test]
fn remove_project_cascades_its_sessions_and_leaves_other_projects() {
    let (_dir, store) = temp_store();
    add_project(&store, "/home/user/work/hive");
    add_project(&store, "/home/user/work/salistica");
    let removed_session = session("s-1", "/home/user/work/hive", SessionState::Stopped);
    let kept_session = session("s-2", "/home/user/work/salistica", SessionState::Done);
    store.insert_session(&removed_session).expect("insert s-1");
    store.insert_session(&kept_session).expect("insert s-2");

    assert!(store
        .remove_project("/home/user/work/hive")
        .expect("remove project with sessions must not hit a foreign key error"));
    assert!(store
        .project("/home/user/work/hive")
        .expect("get removed project")
        .is_none());
    assert!(store
        .session(&removed_session.id)
        .expect("get removed session")
        .is_none());
    assert!(store
        .project("/home/user/work/salistica")
        .expect("get kept project")
        .is_some());
    assert!(store
        .session(&kept_session.id)
        .expect("get kept session")
        .is_some());
    assert!(!store
        .remove_project("/home/user/work/missing")
        .expect("remove missing project"));
}

#[test]
fn sessions_crud_and_filters() {
    let (_dir, store) = temp_store();
    add_project(&store, "/home/user/work/hive");
    add_project(&store, "/home/user/work/salistica");

    let running = session("s-1", "/home/user/work/hive", SessionState::Running);
    let done = session("s-2", "/home/user/work/salistica", SessionState::Done);
    store.insert_session(&running).expect("insert 1");
    store.insert_session(&done).expect("insert 2");

    let loaded = store.session(&running.id).expect("get").expect("exists");
    assert_eq!(loaded, running);

    assert_eq!(
        store
            .sessions(&SessionFilter::default())
            .expect("all")
            .len(),
        2
    );

    let by_project = store
        .sessions(&SessionFilter {
            project: Some("/home/user/work/hive".to_owned()),
            ..SessionFilter::default()
        })
        .expect("by project");
    assert_eq!(by_project.len(), 1);
    assert_eq!(by_project[0].id, running.id);

    let by_state = store
        .sessions(&SessionFilter {
            state: Some(SessionState::Done),
            ..SessionFilter::default()
        })
        .expect("by state");
    assert_eq!(by_state.len(), 1);
    assert_eq!(by_state[0].id, done.id);

    let limited = store
        .sessions(&SessionFilter {
            limit: Some(1),
            ..SessionFilter::default()
        })
        .expect("limited");
    assert_eq!(limited.len(), 1);

    store
        .update_session_state(&running.id, SessionState::WaitingUser, 1_765_000_300)
        .expect("state transition");
    let loaded = store.session(&running.id).expect("get").expect("exists");
    assert_eq!(loaded.state, SessionState::WaitingUser);
    assert_eq!(loaded.updated_at, 1_765_000_300);

    let mut renamed = loaded;
    renamed.title = Some("Renamed".to_owned());
    store.update_session(&renamed).expect("update");
    let loaded = store.session(&running.id).expect("get").expect("exists");
    assert_eq!(loaded.title.as_deref(), Some("Renamed"));

    assert!(store.delete_session(&done.id).expect("delete"));
    assert!(!store.delete_session(&done.id).expect("delete again"));
    assert_eq!(
        store
            .sessions(&SessionFilter::default())
            .expect("all")
            .len(),
        1
    );
}

#[test]
fn events_are_stored_per_session() {
    let (_dir, store) = temp_store();
    add_project(&store, "/home/user/work/hive");
    let s1 = session("s-1", "/home/user/work/hive", SessionState::Running);
    let s2 = session("s-2", "/home/user/work/hive", SessionState::Running);
    store.insert_session(&s1).expect("insert s1");
    store.insert_session(&s2).expect("insert s2");

    store
        .append_event(Some(&s1.id), "agent_start", &json!({"n": 1}), 100)
        .expect("event 1");
    store
        .append_event(
            Some(&s1.id),
            "message_update",
            &json!({"delta": "Hello"}),
            101,
        )
        .expect("event 2");
    store
        .append_event(
            Some(&s1.id),
            "agent_settled",
            &json!({"aborted": false}),
            102,
        )
        .expect("event 3");
    store
        .append_event(Some(&s2.id), "agent_start", &json!({"n": 1}), 100)
        .expect("other session");
    store
        .append_event(None, "daemon.error", &json!({"message": "boom"}), 103)
        .expect("global event");

    let events = store
        .events_for_session(&s1.id, None)
        .expect("events for s1");
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].kind, "agent_start");
    assert_eq!(events[0].payload, json!({"n": 1}));
    assert_eq!(events[1].payload, json!({"delta": "Hello"}));
    assert_eq!(events[2].ts, 102);

    let limited = store
        .events_for_session(&s1.id, Some(1))
        .expect("limited events");
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].kind, "agent_start");

    assert_eq!(store.events_for_session(&s2.id, None).expect("s2").len(), 1);
}

#[test]
fn tracker_writes_transitions() {
    let (_dir, store) = temp_store();
    let id = store
        .insert_tracker_write(&NewTrackerWrite {
            source: "nexus".to_owned(),
            target_id: "26530".to_owned(),
            action: "status.in_progress".to_owned(),
            request: json!({"status": "in_progress", "timer": true}),
            ts: 1_765_000_000,
        })
        .expect("insert write");

    let write = store.tracker_write(id).expect("get").expect("exists");
    assert_eq!(write.status, TrackerWriteStatus::Proposed);
    assert!(!write.is_terminal());
    assert_eq!(
        write.request,
        json!({"status": "in_progress", "timer": true})
    );

    store
        .set_tracker_write_status(id, TrackerWriteStatus::Confirmed)
        .expect("confirm");
    assert_eq!(
        store.tracker_write(id).expect("get").unwrap().status,
        TrackerWriteStatus::Confirmed
    );

    store
        .set_tracker_write_status(id, TrackerWriteStatus::Done)
        .expect("done");
    let write = store.tracker_write(id).expect("get").unwrap();
    assert_eq!(write.status, TrackerWriteStatus::Done);
    assert!(write.is_terminal());
    assert_eq!(store.tracker_writes().expect("list").len(), 1);
}

#[test]
fn integrity_check_reports_ok() {
    let (_dir, store) = temp_store();
    assert_eq!(store.integrity_check().expect("integrity check"), "ok");
}
