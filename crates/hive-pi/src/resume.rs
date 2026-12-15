//! Resuming an existing pi session file (T11, spec §3 UC-7, §5.1, §14).
//!
//! Red specification skeleton: types and signatures are final, behavior is filled in by T11.

use std::path::Path;

use serde_json::Value;

/// Errors of parsing or resuming a pi session file.
#[derive(Debug, thiserror::Error)]
pub enum ResumeError {
    /// I/O error other than a missing session file.
    #[error("io error: {0}")]
    Io(String),
    /// Session file is missing or deleted: history is unavailable (spec §14).
    #[error("session history is unavailable: {0}")]
    Unavailable(String),
    /// Malformed JSONL or a header that is not a `type:"session"` record.
    #[error("invalid session file: {0}")]
    Invalid(String),
}

/// One session restored from a pi JSONL session file.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumedSession {
    /// `id` from the `type:"session"` header.
    pub session_id: String,
    /// `cwd` from the header, when present.
    pub cwd: Option<String>,
    /// `AgentMessage` values from `type:"message"` entries, in file order.
    pub messages: Vec<Value>,
}

/// Arguments for resuming an existing pi session: `["--session", <path>]` (spec §5.1).
pub fn resume_args(_session_file: &Path) -> Vec<String> {
    todo!("T11: build `--session <path>` resume arguments")
}

/// Parses a pi session JSONL file: a version >= 3 `type:"session"` header followed by entries.
///
/// Missing files map to [`ResumeError::Unavailable`]; malformed JSON or a non-session header map
/// to [`ResumeError::Invalid`]. Unknown entry types and blank lines are skipped.
pub fn parse_session_file(_path: &Path) -> Result<ResumedSession, ResumeError> {
    todo!("T11: parse a pi session JSONL file into a resumable session")
}
