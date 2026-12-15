//! Integration with `pi --mode rpc`, see spec §5.
//!
//! This crate currently contains the wire types (commands, events, extension UI records), the
//! JSONL transport, spawn and the synchronous client (T3). T12 adds the extension UI bridge.

pub mod client;
pub mod command;
pub mod event;
pub mod pipeline_inside;
pub mod protocol;
pub mod resume;
pub mod spawn;
pub mod state;
pub mod transport;
pub mod ui;
pub mod ui_bridge;

pub use client::PiClient;
pub use command::{Command, ALLOWED_COMMANDS};
pub use event::Event;
pub use protocol::{parse_record, PiResponse, Record};
pub use spawn::{spawn, PiProcess, SpawnOptions};
pub use state::{apply_ui_request, apply_ui_response, provider_error_reason, state_transition};
pub use transport::FrameReader;
pub use ui::{ExtensionUiRequest, ExtensionUiResponse};

/// Errors of the pi client.
#[derive(Debug, thiserror::Error)]
pub enum PiError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON record: {0}")]
    Json(#[from] serde_json::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("pi process is not running")]
    NotRunning,
    #[error("pi command failed: {0}")]
    CommandFailed(String),
    #[error("pi command timed out")]
    Timeout,
}
