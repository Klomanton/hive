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

/// Ordered, additive migrations. Index in this slice is the schema version.
pub const MIGRATIONS: &[&str] = &[MIGRATION_001];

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
