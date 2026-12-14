//! Protocol errors, see spec §6.

use serde::{Deserialize, Serialize};

/// Machine-readable error codes carried by `{"id":...,"error":{...}}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed request or bad parameters.
    InvalidRequest,
    /// The method is not part of the v1 protocol.
    UnknownMethod,
    /// Referenced project, session or task does not exist.
    NotFound,
    /// The request conflicts with the current state.
    Conflict,
    /// Not implemented yet.
    NotImplemented,
    /// Unexpected daemon-side failure.
    Internal,
    /// The operation did not finish in time.
    Timeout,
    /// Client and daemon speak incompatible protocol versions.
    VersionMismatch,
    /// An `events.subscribe` sequence number was skipped; fetch `state.snapshot` first.
    ResyncRequired,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::UnknownMethod => "unknown_method",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::NotImplemented => "not_implemented",
            Self::Internal => "internal",
            Self::Timeout => "timeout",
            Self::VersionMismatch => "version_mismatch",
            Self::ResyncRequired => "resync_required",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error payload of a failed response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl IpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, message)
    }

    pub fn unknown_method(method: &str) -> Self {
        Self::new(
            ErrorCode::UnknownMethod,
            format!("unknown method `{method}`"),
        )
    }

    pub fn not_found(what: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, what)
    }

    pub fn version_mismatch(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::VersionMismatch, message)
    }

    pub fn resync_required(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ResyncRequired, message)
    }
}
