//! JSONL protocol between the hive daemon and its clients, see spec §6.
//!
//! The transport is a unix stream socket; every record is one JSON object terminated by `\n`.
//! A carriage return before the line feed is tolerated when reading.

pub mod error;
pub mod events;
pub mod methods;
pub mod seq;
pub mod wire;

pub use error::{ErrorCode, IpcError};
pub use events::{event_names, Event};
pub use methods::{
    is_known_method, METHODS, METHOD_DAEMON_SHUTDOWN, METHOD_EVENTS_SUBSCRIBE, METHOD_HELLO,
    METHOD_MODULES_ACT, METHOD_MODULES_CONFIGURE, METHOD_MODULES_ITEM, METHOD_MODULES_ITEMS,
    METHOD_MODULES_LIST, METHOD_NOTIFY_TEST, METHOD_PROJECTS_ADD, METHOD_PROJECTS_LIST,
    METHOD_PROJECTS_REMOVE, METHOD_SESSIONS_ABORT, METHOD_SESSIONS_CLOSE, METHOD_SESSIONS_CREATE,
    METHOD_SESSIONS_FOLLOW_UP, METHOD_SESSIONS_INPUT, METHOD_SESSIONS_LIST,
    METHOD_SESSIONS_MESSAGES, METHOD_SESSIONS_PROMPT, METHOD_SESSIONS_RENAME,
    METHOD_SESSIONS_RESIZE, METHOD_SESSIONS_RESUME, METHOD_SESSIONS_SET_MODEL,
    METHOD_SESSIONS_SET_THINKING, METHOD_SESSIONS_STEER, METHOD_SESSIONS_TERMINAL,
    METHOD_SETTINGS_APPLY, METHOD_STATE_SNAPSHOT, METHOD_SUBS_STATUS,
};
pub use seq::SeqGuard;

pub use wire::{
    check_protocol, decode_line, encode_line, HelloParams, HelloResult, Request, Response,
    PROTOCOL_MAJOR, PROTOCOL_VERSION,
};

/// Encodes raw bytes as standard base64 (with padding) for IPC payloads.
pub fn encode_bytes(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Decodes standard base64 bytes from an IPC payload.
pub fn decode_bytes(text: &str) -> Result<Vec<u8>, IpcError> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|err| IpcError::invalid_request(format!("invalid base64 data: {err}")))
}

/// Version of the daemon itself, reported by `hello`.
pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");
