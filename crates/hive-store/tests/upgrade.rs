//! Database upgrade test (T24, spec §15 and §17.5):
//! a schema-version-1 fixture migrates to the current schema without losing rows.

use std::path::PathBuf;

use hive_core::{SessionId, SessionState};
use hive_store::{
    migrations::MIGRATION_001, ModuleActionStatus, NewModuleAction, Store, SCHEMA_VERSION,
};
use rusqlite::{params, Connection};
use serde_json::json;

#[test]
fn upgrade_from_schema_v1_preserves_data_and_adds_module_tables() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("hive.db");

    // Build a schema version 1 database with the previous release's tables and sample rows.
    {
        let conn = Connection::open(&path).expect("open v1 database");
        conn.execute_batch(MIGRATION_001)
            .expect("apply migration 001");
        conn.pragma_update(None, "user_version", 1)
            .expect("set user_version = 1");

        conn.execute(
            "INSERT INTO projects(path, name, added_at, last_used_at)
             VALUES(?1, ?2, ?3, ?4)",
            params![
                "/home/user/work/hive",
                "hive",
                1_765_000_000_i64,
                1_765_000_500_i64,
            ],
        )
        .expect("insert project");

        conn.execute(
            "INSERT INTO sessions(
                 id, project_path, title, preset, model, thinking, state,
                 pi_session_id, pi_session_file, created_at, updated_at, ended_at, last_error
             )
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                "s-keep",
                "/home/user/work/hive",
                "Fix PVZ",
                "planner",
                "opencode/deepseek",
                "high",
                "waiting_user",
                "pi-s-keep",
                "/tmp/pi-s-keep.jsonl",
                1_765_000_000_i64,
                1_765_000_100_i64,
                None::<i64>,
                None::<String>,
            ],
        )
        .expect("insert session");

        conn.execute(
            "INSERT INTO events(session_id, kind, payload, ts)
             VALUES(?1, ?2, ?3, ?4)",
            params!["s-keep", "agent_start", r#"{"n":1}"#, 1_765_000_000_i64,],
        )
        .expect("insert event");

        conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)",
            params!["default_preset", "planner"],
        )
        .expect("insert setting");

        conn.execute(
            "INSERT INTO tracker_writes(source, target_id, action, status, request, response, ts)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                "nexus",
                "26530",
                "status.in_progress",
                "proposed",
                r#"{"status":"in_progress"}"#,
                None::<String>,
                1_765_000_000_i64,
            ],
        )
        .expect("insert tracker write");
    }

    // Reopening with the current store applies the v2 migration.
    let mut store = Store::open(&path).expect("open store (runs v2 migration)");
    assert_eq!(SCHEMA_VERSION, 2);
    assert_eq!(store.user_version().expect("user version"), SCHEMA_VERSION);

    let project = store
        .project("/home/user/work/hive")
        .expect("get project")
        .expect("project row survived upgrade");
    assert_eq!(project.name, "hive");
    assert_eq!(project.added_at, 1_765_000_000);
    assert_eq!(project.last_used_at, Some(1_765_000_500));

    let session = store
        .session(&SessionId::new("s-keep"))
        .expect("get session")
        .expect("session row survived upgrade");
    assert_eq!(session.state, SessionState::WaitingUser);
    assert_eq!(session.title.as_deref(), Some("Fix PVZ"));
    assert_eq!(session.project_path, PathBuf::from("/home/user/work/hive"));

    let events = store
        .events_for_session(&SessionId::new("s-keep"), None)
        .expect("events for session");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "agent_start");
    assert_eq!(events[0].payload, json!({"n": 1}));
    assert_eq!(events[0].ts, 1_765_000_000);

    let writes = store.tracker_writes().expect("tracker writes");
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].target_id, "26530");

    // Running migrations again is idempotent and keeps existing data.
    store.migrate().expect("second migrate");
    store.migrate().expect("third migrate");
    assert_eq!(
        store.user_version().expect("user version after migrate"),
        SCHEMA_VERSION
    );
    assert!(store
        .project("/home/user/work/hive")
        .expect("get project after migrate")
        .is_some());

    // Module tables from migration v2 exist and work after the upgrade.
    assert!(store.modules().expect("modules after upgrade").is_empty());
    let action_id = store
        .record_module_action(&NewModuleAction {
            module: "demo".to_owned(),
            item_id: "demo-1".to_owned(),
            action: "status.in_progress".to_owned(),
            status: ModuleActionStatus::Proposed,
            idempotency_key: Some("upgrade-test-key".to_owned()),
            request: Some(json!({"status": "in_progress"})),
            response: None,
            ts: 1_765_000_200,
        })
        .expect("record module action after upgrade");
    let stored = store
        .module_action(action_id)
        .expect("get module action")
        .expect("module action row exists");
    assert_eq!(stored.status, ModuleActionStatus::Proposed);

    // Settings has no Store API; verify the row and version through a raw connection.
    let raw = Connection::open(&path).expect("reopen raw connection");
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("raw user_version");
    assert_eq!(version, i64::from(SCHEMA_VERSION));
    let setting: String = raw
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            ["default_preset"],
            |row| row.get(0),
        )
        .expect("settings row survived upgrade");
    assert_eq!(setting, "planner");
}
