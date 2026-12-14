//! Store errors.

use hive_core::UnknownSessionState;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid session state stored in database: {0}")]
    SessionState(#[from] UnknownSessionState),
    #[error("invalid tracker write status stored in database: {0}")]
    TrackerStatus(String),
    #[error("invalid JSON in column `{column}`: {source}")]
    Json {
        column: &'static str,
        #[source]
        source: serde_json::Error,
    },
}
