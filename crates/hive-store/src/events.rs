//! Session event log.

use hive_core::SessionId;
use rusqlite::{params, Connection};
use serde_json::Value;

use crate::error::StoreError;

/// One row of the `events` table.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub id: i64,
    pub session_id: Option<SessionId>,
    pub kind: String,
    pub payload: Value,
    pub ts: i64,
}

pub fn append(
    conn: &Connection,
    session_id: Option<&SessionId>,
    kind: &str,
    payload: &Value,
    ts: i64,
) -> Result<i64, StoreError> {
    let payload = serde_json::to_string(payload).map_err(|source| StoreError::Json {
        column: "events.payload",
        source,
    })?;
    conn.execute(
        "INSERT INTO events(session_id, kind, payload, ts) VALUES(?1, ?2, ?3, ?4)",
        params![session_id.map(SessionId::as_str), kind, payload, ts],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_for_session(
    conn: &Connection,
    session_id: &SessionId,
    limit: Option<u32>,
) -> Result<Vec<StoredEvent>, StoreError> {
    let limit = limit.unwrap_or(u32::MAX);
    let mut stmt = conn.prepare(
        "SELECT id, session_id, kind, payload, ts FROM events
         WHERE session_id = ?1
         ORDER BY ts, id
         LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![session_id.as_str(), limit], |row| {
            let payload: Option<String> = row.get(3)?;
            Ok(StoredEvent {
                id: row.get(0)?,
                session_id: row.get::<_, Option<String>>(1)?.map(SessionId::new),
                kind: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                payload: payload
                    .as_deref()
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or(Value::Null),
                ts: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}
