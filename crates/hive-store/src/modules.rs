//! External module records, cached items and action audit log, see spec §8.2 and §9.2.
//!
//! Payloads are stored as JSON text and surfaced as `serde_json::Value`; this crate intentionally
//! does not depend on `hive-mod-api`.

use std::fmt;
use std::str::FromStr;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::StoreError;

/// Persistent state of a registered module (`modules` table).
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleRecord {
    pub id: String,
    pub version: Option<String>,
    pub enabled: bool,
    pub config: Option<Value>,
    pub last_error: Option<String>,
}

/// Lifecycle of a module action (`module_actions.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleActionStatus {
    Proposed,
    Confirmed,
    Done,
    Failed,
    Skipped,
}

impl ModuleActionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Confirmed => "confirmed",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Skipped)
    }
}

impl fmt::Display for ModuleActionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when parsing an unknown module action status string.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid module action status: {0}")]
pub struct UnknownModuleActionStatus(pub String);

impl FromStr for ModuleActionStatus {
    type Err = UnknownModuleActionStatus;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proposed" => Ok(Self::Proposed),
            "confirmed" => Ok(Self::Confirmed),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "skipped" => Ok(Self::Skipped),
            other => Err(UnknownModuleActionStatus(other.to_owned())),
        }
    }
}

/// A module action before it is recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct NewModuleAction {
    pub module: String,
    pub item_id: String,
    pub action: String,
    pub status: ModuleActionStatus,
    pub idempotency_key: Option<String>,
    pub request: Option<Value>,
    pub response: Option<Value>,
    pub ts: i64,
}

/// A stored module action audit row.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredModuleAction {
    pub id: i64,
    pub module: String,
    pub item_id: String,
    pub action: String,
    pub status: ModuleActionStatus,
    pub idempotency_key: Option<String>,
    pub request: Option<Value>,
    pub response: Option<Value>,
    pub ts: i64,
}

pub fn upsert_module(conn: &Connection, module: &ModuleRecord) -> Result<(), StoreError> {
    let config = optional_to_json(module.config.as_ref(), "modules.config")?;
    conn.execute(
        "INSERT INTO modules(id, version, enabled, config, last_error)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
             version = excluded.version,
             enabled = excluded.enabled,
             config = excluded.config,
             last_error = excluded.last_error",
        params![
            module.id,
            module.version,
            module.enabled as i64,
            config,
            module.last_error,
        ],
    )?;
    Ok(())
}

pub fn list_modules(conn: &Connection) -> Result<Vec<ModuleRecord>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT id, version, enabled, config, last_error FROM modules ORDER BY id")?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, version, enabled, config, last_error)| {
            Ok(ModuleRecord {
                id,
                version,
                enabled: enabled != 0,
                config: parse_json_opt(config, "modules.config")?,
                last_error,
            })
        })
        .collect()
}

pub fn set_module_last_error(
    conn: &Connection,
    id: &str,
    last_error: Option<&str>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE modules SET last_error = ?2 WHERE id = ?1",
        params![id, last_error],
    )?;
    Ok(())
}

pub fn set_module_enabled(conn: &Connection, id: &str, enabled: bool) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE modules SET enabled = ?2 WHERE id = ?1",
        params![id, enabled as i64],
    )?;
    Ok(())
}

pub fn replace_module_items(
    conn: &Connection,
    module: &str,
    items: &[(String, Value)],
    fetched_at: i64,
) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM module_items WHERE module = ?1", [module])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO module_items(module, item_id, payload, fetched_at)
             VALUES(?1, ?2, ?3, ?4)",
        )?;
        for (item_id, payload) in items {
            let payload = payload.to_string();
            stmt.execute(params![module, item_id, payload, fetched_at])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn module_items(conn: &Connection, module: &str) -> Result<Vec<(String, Value)>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT item_id, payload FROM module_items WHERE module = ?1 ORDER BY rowid")?;
    let rows = stmt
        .query_map([module], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(item_id, payload)| {
            let payload = parse_json(&payload, "module_items.payload")?;
            Ok((item_id, payload))
        })
        .collect()
}

pub fn module_items_fetched_at(conn: &Connection, module: &str) -> Result<Option<i64>, StoreError> {
    let fetched_at = conn.query_row(
        "SELECT MAX(fetched_at) FROM module_items WHERE module = ?1",
        [module],
        |row| row.get::<_, Option<i64>>(0),
    )?;
    Ok(fetched_at)
}

pub fn clear_module_items(conn: &Connection, module: &str) -> Result<(), StoreError> {
    conn.execute("DELETE FROM module_items WHERE module = ?1", [module])?;
    Ok(())
}

pub fn record_module_action(
    conn: &Connection,
    action: &NewModuleAction,
) -> Result<i64, StoreError> {
    let request = optional_to_json(action.request.as_ref(), "module_actions.request")?;
    let response = optional_to_json(action.response.as_ref(), "module_actions.response")?;
    let id = conn.query_row(
        "INSERT INTO module_actions(
             module, item_id, action, status, idempotency_key, request, response, ts
         )
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(idempotency_key) WHERE idempotency_key IS NOT NULL DO UPDATE SET
             status = excluded.status,
             request = excluded.request,
             response = excluded.response,
             ts = excluded.ts
         RETURNING id",
        params![
            action.module,
            action.item_id,
            action.action,
            action.status.as_str(),
            action.idempotency_key,
            request,
            response,
            action.ts,
        ],
        |row| row.get(0),
    )?;
    Ok(id)
}

pub fn module_action(conn: &Connection, id: i64) -> Result<Option<StoredModuleAction>, StoreError> {
    let raw = conn
        .query_row(
            "SELECT id, module, item_id, action, status, idempotency_key, request, response, ts
             FROM module_actions WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            },
        )
        .optional()?;
    raw.map(stored_action_from_raw).transpose()
}

pub fn module_actions(
    conn: &Connection,
    module: Option<&str>,
) -> Result<Vec<StoredModuleAction>, StoreError> {
    let sql = match module {
        Some(_) => {
            "SELECT id, module, item_id, action, status, idempotency_key, request, response, ts
             FROM module_actions WHERE module = ?1 ORDER BY ts, id"
        }
        None => {
            "SELECT id, module, item_id, action, status, idempotency_key, request, response, ts
             FROM module_actions ORDER BY ts, id"
        }
    };
    let mut stmt = conn.prepare(sql)?;
    let map_row = |row: &rusqlite::Row<'_>| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, i64>(8)?,
        ))
    };
    let rows = match module {
        Some(module) => stmt
            .query_map([module], map_row)?
            .collect::<Result<Vec<_>, _>>()?,
        None => stmt
            .query_map([], map_row)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    rows.into_iter().map(stored_action_from_raw).collect()
}

type RawAction = (
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

fn stored_action_from_raw(raw: RawAction) -> Result<StoredModuleAction, StoreError> {
    let (id, module, item_id, action, status, idempotency_key, request, response, ts) = raw;
    let status = ModuleActionStatus::from_str(&status).map_err(|err| {
        StoreError::Sqlite(rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            Box::new(err),
        ))
    })?;
    Ok(StoredModuleAction {
        id,
        module,
        item_id,
        action,
        status,
        idempotency_key,
        request: parse_json_opt(request, "module_actions.request")?,
        response: parse_json_opt(response, "module_actions.response")?,
        ts,
    })
}

fn optional_to_json(
    value: Option<&Value>,
    column: &'static str,
) -> Result<Option<String>, StoreError> {
    value
        .map(|value| {
            serde_json::to_string(value).map_err(|source| StoreError::Json { column, source })
        })
        .transpose()
}

fn parse_json(text: &str, column: &'static str) -> Result<Value, StoreError> {
    serde_json::from_str(text).map_err(|source| StoreError::Json { column, source })
}

fn parse_json_opt(text: Option<String>, column: &'static str) -> Result<Option<Value>, StoreError> {
    text.map(|text| parse_json(&text, column)).transpose()
}
