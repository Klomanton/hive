//! Event records pushed by the daemon, see spec §6.2.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Event names of protocol version 1.
pub mod event_names {
    pub const SESSIONS_CREATED: &str = "sessions.created";
    pub const SESSIONS_UPDATED: &str = "sessions.updated";
    pub const SESSIONS_REMOVED: &str = "sessions.removed";
    pub const SESSION_MESSAGE: &str = "session.message";
    pub const SESSION_DELTA: &str = "session.delta";
    pub const SESSION_TOOL: &str = "session.tool";
    pub const SESSION_STATE: &str = "session.state";
    pub const SESSION_QUEUE: &str = "session.queue";
    pub const SESSION_STATS: &str = "session.stats";
    pub const SESSION_UI_REQUEST: &str = "session.ui_request";
    pub const MODULES_ITEMS_UPDATED: &str = "modules.items_updated";
    pub const MODULES_STATE: &str = "modules.state";
    pub const SUBS_CHANGED: &str = "subs.changed";
    pub const DAEMON_ERROR: &str = "daemon.error";

    /// All event names of protocol version 1.
    pub const ALL: &[&str] = &[
        SESSIONS_CREATED,
        SESSIONS_UPDATED,
        SESSIONS_REMOVED,
        SESSION_MESSAGE,
        SESSION_DELTA,
        SESSION_TOOL,
        SESSION_STATE,
        SESSION_QUEUE,
        SESSION_STATS,
        SESSION_UI_REQUEST,
        MODULES_ITEMS_UPDATED,
        MODULES_STATE,
        SUBS_CHANGED,
        DAEMON_ERROR,
    ];
}

/// One server-pushed event. `seq` is present for subscription streams.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub event: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

impl Event {
    pub fn new(event: impl Into<String>, data: Value) -> Self {
        Self {
            event: event.into(),
            data,
            seq: None,
        }
    }

    pub fn with_seq(event: impl Into<String>, data: Value, seq: u64) -> Self {
        Self {
            event: event.into(),
            data,
            seq: Some(seq),
        }
    }
}
