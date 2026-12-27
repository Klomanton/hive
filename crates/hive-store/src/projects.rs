//! Project repository.

use hive_core::Project;
use rusqlite::{params, Connection, OptionalExtension};

use crate::error::StoreError;

pub fn upsert(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO projects(path, name, added_at, last_used_at)
         VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(path) DO UPDATE SET
             name = excluded.name,
             last_used_at = excluded.last_used_at",
        params![
            project.path.to_string_lossy(),
            project.name,
            project.added_at,
            project.last_used_at,
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, path: &str) -> Result<Option<Project>, StoreError> {
    let project = conn
        .query_row(
            "SELECT path, name, added_at, last_used_at FROM projects WHERE path = ?1",
            [path],
            |row| {
                Ok(Project {
                    path: row.get::<_, String>(0)?.into(),
                    name: row.get(1)?,
                    added_at: row.get(2)?,
                    last_used_at: row.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(project)
}

pub fn list(conn: &Connection) -> Result<Vec<Project>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT path, name, added_at, last_used_at FROM projects ORDER BY added_at, path",
    )?;
    let projects = stmt
        .query_map([], |row| {
            Ok(Project {
                path: row.get::<_, String>(0)?.into(),
                name: row.get(1)?,
                added_at: row.get(2)?,
                last_used_at: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(projects)
}

pub fn remove(conn: &Connection, path: &str) -> Result<bool, StoreError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM sessions WHERE project_path = ?1", [path])?;
    let removed = tx.execute("DELETE FROM projects WHERE path = ?1", [path])?;
    tx.commit()?;
    Ok(removed > 0)
}

pub fn touch_last_used(conn: &Connection, path: &str, last_used_at: i64) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE projects SET last_used_at = ?2 WHERE path = ?1",
        params![path, last_used_at],
    )?;
    Ok(())
}
