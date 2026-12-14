//! Session repository.

use std::path::PathBuf;
use std::str::FromStr;

use hive_core::{SessionId, SessionState, SessionSummary};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};

use crate::error::StoreError;

/// Optional filters of `sessions.list`, see spec §6.1.
#[derive(Debug, Clone, Default)]
pub struct SessionFilter {
    pub project: Option<String>,
    pub state: Option<SessionState>,
    pub limit: Option<u32>,
}

const COLUMNS: &str = "id, project_path, title, preset, model, thinking, state, \
                       pi_session_id, pi_session_file, created_at, updated_at, ended_at, last_error";

pub fn insert(conn: &Connection, session: &SessionSummary) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO sessions(id, project_path, title, preset, model, thinking, state,
                              pi_session_id, pi_session_file, created_at, updated_at,
                              ended_at, last_error)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            session.id.as_str(),
            session.project_path.to_string_lossy(),
            session.title,
            session.preset,
            session.model,
            session.thinking,
            session.state.as_str(),
            session.pi_session_id,
            session
                .pi_session_file
                .as_ref()
                .map(|path| path.to_string_lossy()),
            session.created_at,
            session.updated_at,
            session.ended_at,
            session.last_error,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &SessionId) -> Result<Option<SessionSummary>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1");
    let session = conn
        .query_row(&sql, [id.as_str()], row_to_summary)
        .optional()?;
    Ok(session)
}

pub fn list(conn: &Connection, filter: &SessionFilter) -> Result<Vec<SessionSummary>, StoreError> {
    let mut sql = format!("SELECT {COLUMNS} FROM sessions");
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(project) = &filter.project {
        clauses.push(format!("project_path = ?{}", values.len() + 1));
        values.push(Value::Text(project.clone()));
    }
    if let Some(state) = filter.state {
        clauses.push(format!("state = ?{}", values.len() + 1));
        values.push(Value::Text(state.as_str().to_owned()));
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY updated_at DESC, id");
    if let Some(limit) = filter.limit {
        sql.push_str(&format!(" LIMIT {limit}"));
    }

    let mut stmt = conn.prepare(&sql)?;
    let sessions = stmt
        .query_map(params_from_iter(values.iter()), row_to_summary)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(sessions)
}

pub fn update(conn: &Connection, session: &SessionSummary) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE sessions SET
             project_path = ?2, title = ?3, preset = ?4, model = ?5, thinking = ?6,
             state = ?7, pi_session_id = ?8, pi_session_file = ?9, updated_at = ?10,
             ended_at = ?11, last_error = ?12
         WHERE id = ?1",
        params![
            session.id.as_str(),
            session.project_path.to_string_lossy(),
            session.title,
            session.preset,
            session.model,
            session.thinking,
            session.state.as_str(),
            session.pi_session_id,
            session
                .pi_session_file
                .as_ref()
                .map(|path| path.to_string_lossy()),
            session.updated_at,
            session.ended_at,
            session.last_error,
        ],
    )?;
    Ok(())
}

pub fn update_state(
    conn: &Connection,
    id: &SessionId,
    state: SessionState,
    updated_at: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE sessions SET state = ?2, updated_at = ?3 WHERE id = ?1",
        params![id.as_str(), state.as_str(), updated_at],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, id: &SessionId) -> Result<bool, StoreError> {
    let removed = conn.execute("DELETE FROM sessions WHERE id = ?1", [id.as_str()])?;
    Ok(removed > 0)
}

fn row_to_summary(row: &Row<'_>) -> rusqlite::Result<SessionSummary> {
    let state_text: String = row.get(6)?;
    let state = SessionState::from_str(&state_text).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(err))
    })?;
    let pi_session_file: Option<String> = row.get(8)?;
    Ok(SessionSummary {
        id: SessionId::new(row.get::<_, String>(0)?),
        project_path: PathBuf::from(row.get::<_, String>(1)?),
        title: row.get(2)?,
        preset: row.get(3)?,
        model: row.get(4)?,
        thinking: row.get(5)?,
        state,
        pi_session_id: row.get(7)?,
        pi_session_file: pi_session_file.map(PathBuf::from),
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        ended_at: row.get(11)?,
        last_error: row.get(12)?,
    })
}
