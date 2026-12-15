//! Resuming an existing pi session file (T11, spec §3 UC-7, §5.1, §14).
//!
//! Red specification skeleton: types and signatures are final, behavior is filled in by T11.

use std::fs;
use std::io::ErrorKind;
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
pub fn resume_args(session_file: &Path) -> Vec<String> {
    vec![
        "--session".to_owned(),
        session_file.to_string_lossy().into_owned(),
    ]
}

/// Parses a pi session JSONL file: a version >= 3 `type:"session"` header followed by entries.
///
/// Missing files map to [`ResumeError::Unavailable`]; malformed JSON or a non-session header map
/// to [`ResumeError::Invalid`]. Unknown entry types and blank lines are skipped.
pub fn parse_session_file(path: &Path) -> Result<ResumedSession, ResumeError> {
    let contents = fs::read_to_string(path).map_err(|err| match err.kind() {
        ErrorKind::NotFound => ResumeError::Unavailable(format!("{}: {err}", path.display())),
        _ => ResumeError::Io(format!("{}: {err}", path.display())),
    })?;

    let mut lines = contents.lines().filter(|line| !line.trim().is_empty());

    let header_line = lines
        .next()
        .ok_or_else(|| ResumeError::Invalid("missing session header".to_owned()))?;
    let header: Value = serde_json::from_str(header_line)
        .map_err(|err| ResumeError::Invalid(format!("malformed session header: {err}")))?;
    let header_obj = header
        .as_object()
        .ok_or_else(|| ResumeError::Invalid("session header is not an object".to_owned()))?;

    if header_obj.get("type").and_then(Value::as_str) != Some("session") {
        return Err(ResumeError::Invalid(
            "first entry is not a session header".to_owned(),
        ));
    }
    let version = header_obj
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ResumeError::Invalid("session header has no version".to_owned()))?;
    if version < 3 {
        return Err(ResumeError::Invalid(format!(
            "unsupported session version: {version}"
        )));
    }
    let session_id = header_obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| ResumeError::Invalid("session header has no id".to_owned()))?
        .to_owned();
    let cwd = header_obj
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let mut messages = Vec::new();
    for line in lines {
        let entry: Value = serde_json::from_str(line)
            .map_err(|err| ResumeError::Invalid(format!("malformed session entry: {err}")))?;
        let entry_obj = entry
            .as_object()
            .ok_or_else(|| ResumeError::Invalid("session entry is not an object".to_owned()))?;
        if entry_obj.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let message = entry_obj
            .get("message")
            .cloned()
            .ok_or_else(|| ResumeError::Invalid("message entry has no message".to_owned()))?;
        messages.push(message);
    }

    Ok(ResumedSession {
        session_id,
        cwd,
        messages,
    })
}
