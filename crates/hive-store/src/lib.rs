//! SQLite storage for hive: projects, sessions, events and tracker writes, see spec §8.2.
//!
//! The database is opened in WAL mode, foreign keys are enforced, and migrations are driven by
//! `PRAGMA user_version`. Every migration is additive and idempotent on re-run.

pub mod error;
pub mod events;
pub mod migrations;
pub mod modules;
pub mod projects;
pub mod sessions;
pub mod tracker;

use std::path::Path;

use rusqlite::Connection;
use rusqlite::OpenFlags;

pub use error::StoreError;
pub use events::StoredEvent;
pub use migrations::SCHEMA_VERSION;
pub use modules::{
    ModuleActionStatus, ModuleRecord, NewModuleAction, StoredModuleAction,
    UnknownModuleActionStatus,
};
pub use sessions::SessionFilter;
pub use tracker::{NewTrackerWrite, TrackerWrite, TrackerWriteStatus};

/// A handle to the hive database.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens (and creates) the database at `path`, configures pragmas and runs migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::from_connection(conn)
    }

    /// Opens an existing database read-only without configuring pragmas or running migrations.
    ///
    /// Intended for diagnostics that must inspect a live database without mutating it.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_millis(2_000))?;
        Ok(Self { conn })
    }

    /// In-memory database, used by tests that do not need WAL.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Self, StoreError> {
        configure(&conn)?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Applies pending migrations. Running it twice is a no-op.
    pub fn migrate(&mut self) -> Result<(), StoreError> {
        migrations::migrate(&mut self.conn)
    }

    pub fn user_version(&self) -> Result<u32, StoreError> {
        migrations::user_version(&self.conn)
    }

    /// Current `PRAGMA journal_mode`, normally `wal` for file databases.
    pub fn journal_mode(&self) -> Result<String, StoreError> {
        let mode: String = self
            .conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        Ok(mode)
    }

    /// Runs `PRAGMA integrity_check` and returns its first row (`ok` on a healthy database).
    pub fn integrity_check(&self) -> Result<String, StoreError> {
        let result: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        Ok(result)
    }

    // -- projects -------------------------------------------------------------------------

    pub fn upsert_project(&self, project: &hive_core::Project) -> Result<(), StoreError> {
        projects::upsert(&self.conn, project)
    }

    pub fn project(&self, path: &str) -> Result<Option<hive_core::Project>, StoreError> {
        projects::get(&self.conn, path)
    }

    pub fn projects(&self) -> Result<Vec<hive_core::Project>, StoreError> {
        projects::list(&self.conn)
    }

    pub fn remove_project(&self, path: &str) -> Result<bool, StoreError> {
        projects::remove(&self.conn, path)
    }

    pub fn touch_project(&self, path: &str, last_used_at: i64) -> Result<(), StoreError> {
        projects::touch_last_used(&self.conn, path, last_used_at)
    }

    // -- sessions -------------------------------------------------------------------------

    pub fn insert_session(&self, session: &hive_core::SessionSummary) -> Result<(), StoreError> {
        sessions::insert(&self.conn, session)
    }

    pub fn session(
        &self,
        id: &hive_core::SessionId,
    ) -> Result<Option<hive_core::SessionSummary>, StoreError> {
        sessions::get(&self.conn, id)
    }

    pub fn sessions(
        &self,
        filter: &SessionFilter,
    ) -> Result<Vec<hive_core::SessionSummary>, StoreError> {
        sessions::list(&self.conn, filter)
    }

    pub fn update_session(&self, session: &hive_core::SessionSummary) -> Result<(), StoreError> {
        sessions::update(&self.conn, session)
    }

    pub fn update_session_state(
        &self,
        id: &hive_core::SessionId,
        state: hive_core::SessionState,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        sessions::update_state(&self.conn, id, state, updated_at)
    }

    pub fn delete_session(&self, id: &hive_core::SessionId) -> Result<bool, StoreError> {
        sessions::delete(&self.conn, id)
    }

    // -- events ---------------------------------------------------------------------------

    pub fn append_event(
        &self,
        session_id: Option<&hive_core::SessionId>,
        kind: &str,
        payload: &serde_json::Value,
        ts: i64,
    ) -> Result<i64, StoreError> {
        events::append(&self.conn, session_id, kind, payload, ts)
    }

    pub fn events_for_session(
        &self,
        session_id: &hive_core::SessionId,
        limit: Option<u32>,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        events::list_for_session(&self.conn, session_id, limit)
    }

    // -- modules --------------------------------------------------------------------------

    pub fn upsert_module(&self, module: &ModuleRecord) -> Result<(), StoreError> {
        modules::upsert_module(&self.conn, module)
    }

    pub fn modules(&self) -> Result<Vec<ModuleRecord>, StoreError> {
        modules::list_modules(&self.conn)
    }

    pub fn list_modules(&self) -> Result<Vec<ModuleRecord>, StoreError> {
        modules::list_modules(&self.conn)
    }

    pub fn set_module_last_error(
        &self,
        id: &str,
        last_error: Option<&str>,
    ) -> Result<(), StoreError> {
        modules::set_module_last_error(&self.conn, id, last_error)
    }

    pub fn set_module_enabled(&self, id: &str, enabled: bool) -> Result<(), StoreError> {
        modules::set_module_enabled(&self.conn, id, enabled)
    }

    pub fn replace_module_items(
        &self,
        module: &str,
        items: &[(String, serde_json::Value)],
        fetched_at: i64,
    ) -> Result<(), StoreError> {
        modules::replace_module_items(&self.conn, module, items, fetched_at)
    }

    pub fn module_items(
        &self,
        module: &str,
    ) -> Result<Vec<(String, serde_json::Value)>, StoreError> {
        modules::module_items(&self.conn, module)
    }

    pub fn module_items_fetched_at(&self, module: &str) -> Result<Option<i64>, StoreError> {
        modules::module_items_fetched_at(&self.conn, module)
    }

    pub fn clear_module_items(&self, module: &str) -> Result<(), StoreError> {
        modules::clear_module_items(&self.conn, module)
    }

    pub fn record_module_action(&self, action: &NewModuleAction) -> Result<i64, StoreError> {
        modules::record_module_action(&self.conn, action)
    }

    pub fn module_action(&self, id: i64) -> Result<Option<StoredModuleAction>, StoreError> {
        modules::module_action(&self.conn, id)
    }

    pub fn module_actions(
        &self,
        module: Option<&str>,
    ) -> Result<Vec<StoredModuleAction>, StoreError> {
        modules::module_actions(&self.conn, module)
    }

    // -- tracker writes -------------------------------------------------------------------

    pub fn insert_tracker_write(&self, write: &NewTrackerWrite) -> Result<i64, StoreError> {
        tracker::insert(&self.conn, write)
    }

    pub fn tracker_write(&self, id: i64) -> Result<Option<TrackerWrite>, StoreError> {
        tracker::get(&self.conn, id)
    }

    pub fn tracker_writes(&self) -> Result<Vec<TrackerWrite>, StoreError> {
        tracker::list(&self.conn)
    }

    pub fn set_tracker_write_status(
        &self,
        id: i64,
        status: TrackerWriteStatus,
    ) -> Result<(), StoreError> {
        tracker::set_status(&self.conn, id, status)
    }
}

/// Opens the database at `path` and runs migrations.
pub fn open(path: impl AsRef<Path>) -> Result<Store, StoreError> {
    Store::open(path)
}

/// Opens a connection that retries `SQLITE_BUSY` with backoff for up to 2 s, see spec §14.
///
/// Besides the per-connection `busy_timeout`, opening and migrating a second connection while the
/// daemon holds a write lock is retried with exponential backoff instead of failing.
pub fn open_with_busy_retry(path: impl AsRef<Path>) -> Result<Store, StoreError> {
    let path = path.as_ref();
    let deadline = std::time::Instant::now() + BUSY_RETRY_LIMIT;
    let mut delay = std::time::Duration::from_millis(5);
    loop {
        match Store::open(path) {
            Ok(store) => return Ok(store),
            Err(err) if is_busy(&err) && std::time::Instant::now() < deadline => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(std::time::Duration::from_millis(200));
            }
            Err(err) => return Err(err),
        }
    }
}

/// Upper bound for `SQLITE_BUSY` retries, see spec §14.
pub const BUSY_RETRY_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// True when the error is SQLite reporting a busy/locked database.
pub fn is_busy(err: &StoreError) -> bool {
    matches!(
        err,
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(sqlite_err, _))
            if matches!(
                sqlite_err.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

fn configure(conn: &Connection) -> Result<(), StoreError> {
    // In-memory databases cannot switch to WAL; that is fine for tests.
    let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    if journal_mode != "memory" {
        conn.pragma_update(None, "journal_mode", "WAL")?;
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(std::time::Duration::from_millis(2_000))?;
    Ok(())
}
