//! Schema migrations driven by `PRAGMA user_version`, see spec §8.2.

use rusqlite::Connection;

use crate::error::StoreError;

/// Migration applied for schema version 1.
pub const MIGRATION_001: &str = r#"
CREATE TABLE IF NOT EXISTS projects(
    path         TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    added_at     INTEGER NOT NULL,
    last_used_at INTEGER
);

CREATE TABLE IF NOT EXISTS sessions(
    id              TEXT PRIMARY KEY,
    project_path    TEXT NOT NULL REFERENCES projects(path),
    title           TEXT,
    preset          TEXT,
    model           TEXT,
    thinking        TEXT,
    state           TEXT NOT NULL,
    pi_session_id   TEXT,
    pi_session_file TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    last_error      TEXT
);

CREATE TABLE IF NOT EXISTS events(
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT,
    kind       TEXT,
    payload    TEXT,
    ts         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tracker_writes(
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    source     TEXT,
    target_id  TEXT,
    action     TEXT,
    status     TEXT,
    request    TEXT,
    response   TEXT,
    ts         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings(
    key   TEXT PRIMARY KEY,
    value TEXT
);

CREATE INDEX IF NOT EXISTS idx_sessions_project_updated
    ON sessions(project_path, updated_at);
CREATE INDEX IF NOT EXISTS idx_sessions_state
    ON sessions(state);
CREATE INDEX IF NOT EXISTS idx_events_session_ts
    ON events(session_id, ts);
"#;

/// Migration applied for schema version 2: external source modules, item cache and action audit.
pub const MIGRATION_002: &str = r#"
CREATE TABLE IF NOT EXISTS modules(
    id         TEXT PRIMARY KEY,
    version    TEXT,
    enabled    INTEGER NOT NULL DEFAULT 1,
    config     TEXT,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS module_items(
    module     TEXT NOT NULL,
    item_id    TEXT NOT NULL,
    payload    TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY(module, item_id)
);

CREATE TABLE IF NOT EXISTS module_actions(
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    module          TEXT NOT NULL,
    item_id         TEXT NOT NULL,
    action          TEXT NOT NULL,
    status          TEXT NOT NULL,
    idempotency_key TEXT,
    request         TEXT,
    response        TEXT,
    ts              INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_module_items_module_fetched
    ON module_items(module, fetched_at);
CREATE INDEX IF NOT EXISTS idx_module_actions_module_item_ts
    ON module_actions(module, item_id, ts);
CREATE UNIQUE INDEX IF NOT EXISTS idx_module_actions_idempotency_key
    ON module_actions(idempotency_key) WHERE idempotency_key IS NOT NULL;
"#;

/// Ordered, additive migrations. Index in this slice is the schema version.
pub const MIGRATIONS: &[&str] = &[MIGRATION_001, MIGRATION_002];

/// Schema version produced by all migrations.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub fn user_version(conn: &Connection) -> Result<u32, StoreError> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(u32::try_from(version).unwrap_or(u32::MAX))
}

pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let mut version = user_version(conn)?;
    while let Some(sql) = MIGRATIONS.get(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        version += 1;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}
