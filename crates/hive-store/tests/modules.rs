use std::path::PathBuf;
use std::str::FromStr;

use hive_core::Project;
use hive_store::{open, ModuleActionStatus, ModuleRecord, NewModuleAction, Store, SCHEMA_VERSION};
use serde_json::json;

fn temp_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open(dir.path().join("hive.db")).expect("open store");
    (dir, store)
}

fn action(
    idempotency_key: Option<&str>,
    status: ModuleActionStatus,
    response: Option<serde_json::Value>,
    ts: i64,
) -> NewModuleAction {
    NewModuleAction {
        module: "demo".to_owned(),
        item_id: "demo-1".to_owned(),
        action: "status.in_progress".to_owned(),
        status,
        idempotency_key: idempotency_key.map(str::to_owned),
        request: Some(json!({"status": "in_progress"})),
        response,
        ts,
    }
}

#[test]
fn migrations_v2_run_and_are_idempotent() {
    let (_dir, mut store) = temp_store();
    assert_eq!(SCHEMA_VERSION, 2);
    assert_eq!(store.user_version().expect("version"), SCHEMA_VERSION);

    store.migrate().expect("second migrate");
    store.migrate().expect("third migrate");
    assert_eq!(store.user_version().expect("version"), SCHEMA_VERSION);
}

#[test]
fn modules_upsert_list_toggle_and_error() {
    let (_dir, store) = temp_store();
    store
        .upsert_module(&ModuleRecord {
            id: "demo".to_owned(),
            version: Some("1.0.0".to_owned()),
            enabled: true,
            config: Some(json!({"items_per_refresh": 20})),
            last_error: None,
        })
        .expect("upsert demo");
    store
        .upsert_module(&ModuleRecord {
            id: "other".to_owned(),
            version: Some("0.1.0".to_owned()),
            enabled: true,
            config: None,
            last_error: None,
        })
        .expect("upsert other");

    let modules = store.modules().expect("list");
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0].id, "demo");
    assert_eq!(modules[0].version.as_deref(), Some("1.0.0"));
    assert!(modules[0].enabled);
    assert_eq!(modules[0].config, Some(json!({"items_per_refresh": 20})));
    assert_eq!(store.list_modules().expect("list alias"), modules);

    store
        .upsert_module(&ModuleRecord {
            id: "demo".to_owned(),
            version: Some("1.1.0".to_owned()),
            enabled: true,
            config: Some(json!({"items_per_refresh": 10})),
            last_error: None,
        })
        .expect("upsert same id updates");
    assert_eq!(store.modules().expect("list").len(), 2);

    store
        .set_module_enabled("demo", false)
        .expect("disable demo");
    store
        .set_module_last_error("demo", Some("boom"))
        .expect("set error");
    let modules = store.modules().expect("list");
    let demo = modules.iter().find(|m| m.id == "demo").expect("demo");
    assert!(!demo.enabled);
    assert_eq!(demo.version.as_deref(), Some("1.1.0"));
    assert_eq!(demo.config, Some(json!({"items_per_refresh": 10})));
    assert_eq!(demo.last_error.as_deref(), Some("boom"));

    store
        .set_module_last_error("demo", None)
        .expect("clear error");
    let demo = store
        .modules()
        .expect("list")
        .into_iter()
        .find(|m| m.id == "demo")
        .expect("demo");
    assert_eq!(demo.last_error, None);
}

#[test]
fn module_items_replace_and_fetched_at() {
    let (_dir, store) = temp_store();
    assert_eq!(
        store
            .module_items_fetched_at("demo")
            .expect("fetched_at empty"),
        None
    );

    store
        .replace_module_items(
            "demo",
            &[
                ("demo-1".to_owned(), json!({"id": "demo-1", "title": "One"})),
                ("demo-2".to_owned(), json!({"id": "demo-2", "title": "Two"})),
            ],
            1000,
        )
        .expect("replace demo");
    store
        .replace_module_items(
            "other",
            &[("other-1".to_owned(), json!({"id": "other-1"}))],
            1001,
        )
        .expect("replace other");

    let items = store.module_items("demo").expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].0, "demo-1");
    assert_eq!(items[0].1, json!({"id": "demo-1", "title": "One"}));
    assert_eq!(items[1].0, "demo-2");
    assert_eq!(
        store.module_items_fetched_at("demo").expect("fetched_at"),
        Some(1000)
    );

    store
        .replace_module_items(
            "demo",
            &[(
                "demo-3".to_owned(),
                json!({"id": "demo-3", "title": "Three"}),
            )],
            2000,
        )
        .expect("replace demo again");

    let items = store.module_items("demo").expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].0, "demo-3");
    assert_eq!(
        store.module_items_fetched_at("demo").expect("fetched_at"),
        Some(2000)
    );

    // Other modules are untouched by replacing demo items.
    let other = store.module_items("other").expect("other items");
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].0, "other-1");
    assert_eq!(
        store
            .module_items_fetched_at("other")
            .expect("other fetched_at"),
        Some(1001)
    );
}

#[test]
fn module_actions_idempotency_updates_existing_row() {
    let (_dir, store) = temp_store();
    let first_id = store
        .record_module_action(&action(
            Some("demo:demo-1:status.in_progress:day:2026-12-14"),
            ModuleActionStatus::Proposed,
            None,
            100,
        ))
        .expect("record first");
    let second_id = store
        .record_module_action(&action(
            Some("demo:demo-1:status.in_progress:day:2026-12-14"),
            ModuleActionStatus::Done,
            Some(json!({"ok": true})),
            101,
        ))
        .expect("record repeat");
    assert_eq!(first_id, second_id);

    let actions = store.module_actions(Some("demo")).expect("actions");
    assert_eq!(actions.len(), 1);
    let stored = store.module_action(first_id).expect("get").expect("exists");
    assert_eq!(stored.id, first_id);
    assert_eq!(stored.status, ModuleActionStatus::Done);
    assert_eq!(stored.response, Some(json!({"ok": true})));
    assert_eq!(stored.request, Some(json!({"status": "in_progress"})));
    assert_eq!(stored.ts, 101);
    assert_eq!(
        stored.idempotency_key.as_deref(),
        Some("demo:demo-1:status.in_progress:day:2026-12-14")
    );
    assert_eq!(
        actions[0].idempotency_key.as_deref(),
        Some("demo:demo-1:status.in_progress:day:2026-12-14")
    );
}

#[test]
fn module_actions_without_key_create_distinct_rows() {
    let (_dir, store) = temp_store();
    let first = store
        .record_module_action(&action(None, ModuleActionStatus::Proposed, None, 100))
        .expect("first null key");
    let second = store
        .record_module_action(&action(None, ModuleActionStatus::Proposed, None, 100))
        .expect("second null key");
    assert_ne!(first, second);
    assert_eq!(
        store.module_actions(Some("demo")).expect("actions").len(),
        2
    );
    assert_eq!(store.module_actions(None).expect("all actions").len(), 2);

    let other_module = NewModuleAction {
        module: "other".to_owned(),
        ..action(None, ModuleActionStatus::Done, None, 101)
    };
    store
        .record_module_action(&other_module)
        .expect("other module action");
    assert_eq!(
        store.module_actions(Some("demo")).expect("demo only").len(),
        2
    );
    assert_eq!(store.module_actions(Some("other")).expect("other").len(), 1);
    assert_eq!(store.module_actions(None).expect("all").len(), 3);
}

#[test]
fn module_actions_have_unique_idempotency_index() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("hive.db");
    let store = open(&path).expect("open");
    store
        .record_module_action(&action(
            Some("unique-key"),
            ModuleActionStatus::Done,
            None,
            1,
        ))
        .expect("record action");
    drop(store);

    let conn = rusqlite::Connection::open(&path).expect("raw open");
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master
             WHERE type = 'index' AND tbl_name = 'module_actions'
               AND name = 'idx_module_actions_idempotency_key'",
            [],
            |row| row.get(0),
        )
        .expect("unique index exists");
    let upper = sql.to_ascii_uppercase();
    assert!(upper.contains("UNIQUE INDEX"), "sql = {sql}");
    assert!(upper.contains("IDEMPOTENCY_KEY"), "sql = {sql}");
    assert!(upper.contains("WHERE"), "sql = {sql}");

    let duplicate = conn.execute(
        "INSERT INTO module_actions(module, item_id, action, status, idempotency_key, ts)
         VALUES('demo', 'demo-1', 'comment', 'done', 'unique-key', 2)",
        [],
    );
    assert!(duplicate.is_err(), "unique index must reject duplicate key");
}

#[test]
fn invalid_module_action_status_is_rejected() {
    assert!(ModuleActionStatus::from_str("done").is_ok());
    let err = ModuleActionStatus::from_str("bogus").expect_err("invalid status");
    assert_eq!(err.0, "bogus");
    assert!(!ModuleActionStatus::Proposed.is_terminal());
    assert!(ModuleActionStatus::Done.is_terminal());
    assert_eq!(ModuleActionStatus::Skipped.to_string(), "skipped");
    assert_eq!(ModuleActionStatus::Failed.as_str(), "failed");
}

#[test]
fn existing_tables_still_work_after_v2_migration() {
    let (_dir, store) = temp_store();
    store
        .upsert_project(&Project {
            path: PathBuf::from("/home/user/work/hive"),
            name: "hive".to_owned(),
            added_at: 1,
            last_used_at: None,
        })
        .expect("project insert");
    assert_eq!(store.projects().expect("projects").len(), 1);

    let event_id = store
        .append_event(None, "module.refreshed", &json!({"module": "demo"}), 42)
        .expect("event insert");
    assert!(event_id > 0);
}
