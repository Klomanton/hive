//! Tracker writes journal, see spec §9.2.

use std::fmt;
use std::str::FromStr;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::StoreError;

/// Lifecycle of a tracker write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerWriteStatus {
    /// Prepared, waiting for the user confirmation.
    Proposed,
    /// Confirmed by the user, not sent yet.
    Confirmed,
    /// Sent successfully.
    Done,
    /// The tracker rejected the write.
    Failed,
    /// The user or the policy skipped the write.
    Skipped,
}

impl TrackerWriteStatus {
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

impl fmt::Display for TrackerWriteStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TrackerWriteStatus {
    type Err = StoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proposed" => Ok(Self::Proposed),
            "confirmed" => Ok(Self::Confirmed),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "skipped" => Ok(Self::Skipped),
            other => Err(StoreError::TrackerStatus(other.to_owned())),
        }
    }
}

/// A write request before it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTrackerWrite {
    pub source: String,
    pub target_id: String,
    pub action: String,
    /// Payload that will be sent to the tracker.
    pub request: Value,
    pub ts: i64,
}

/// A stored tracker write.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackerWrite {
    pub id: i64,
    pub source: String,
    pub target_id: String,
    pub action: String,
    pub status: TrackerWriteStatus,
    pub request: Value,
    pub response: Value,
    pub ts: i64,
}

impl TrackerWrite {
    pub fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }
}

pub fn insert(conn: &Connection, write: &NewTrackerWrite) -> Result<i64, StoreError> {
    let request = serde_json::to_string(&write.request).map_err(|source| StoreError::Json {
        column: "tracker_writes.request",
        source,
    })?;
    conn.execute(
        "INSERT INTO tracker_writes(source, target_id, action, status, request, ts)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            write.source,
            write.target_id,
            write.action,
            TrackerWriteStatus::Proposed.as_str(),
            request,
            write.ts,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<TrackerWrite>, StoreError> {
    let write = conn
        .query_row(
            "SELECT id, source, target_id, action, status, request, response, ts
             FROM tracker_writes WHERE id = ?1",
            [id],
            row_to_write,
        )
        .optional()?;
    Ok(write)
}

pub fn list(conn: &Connection) -> Result<Vec<TrackerWrite>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, source, target_id, action, status, request, response, ts
         FROM tracker_writes ORDER BY ts, id",
    )?;
    let writes = stmt
        .query_map([], row_to_write)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(writes)
}

pub fn set_status(
    conn: &Connection,
    id: i64,
    status: TrackerWriteStatus,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE tracker_writes SET status = ?2 WHERE id = ?1",
        params![id, status.as_str()],
    )?;
    Ok(())
}

fn row_to_write(row: &Row<'_>) -> rusqlite::Result<TrackerWrite> {
    let status_text: String = row.get(4)?;
    let status = TrackerWriteStatus::from_str(&status_text).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(err))
    })?;
    let request: Option<String> = row.get(5)?;
    let response: Option<String> = row.get(6)?;
    Ok(TrackerWrite {
        id: row.get(0)?,
        source: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        target_id: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        action: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        status,
        request: request
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null),
        response: response
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null),
        ts: row.get(7)?,
    })
}
