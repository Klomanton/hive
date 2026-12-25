//! fake-pi scenario format.
//!
//! A scenario is a JSON file describing the `get_state` payload and the steps to play after a
//! `prompt` command. Steps can emit events, ask the client a question and wait for the answer,
//! or terminate the process.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    pub name: String,
    /// Fields merged into the `get_state` response data.
    #[serde(default)]
    pub state: Map<String, Value>,
    /// Messages returned by `get_messages`.
    #[serde(default)]
    pub messages: Vec<Value>,
    /// Models returned by `get_available_models`.
    #[serde(default)]
    pub models: Vec<Value>,
    /// Fields merged into the `get_session_stats` response data.
    #[serde(default)]
    pub stats: Map<String, Value>,
    /// Steps played after a `prompt` command was accepted.
    #[serde(default)]
    pub prompt: Vec<Step>,
    /// Test knob: after every accepted `prompt`, spawn a detached helper process group that
    /// inherits stdout/stderr and keeps the pipes open for this many milliseconds (0 = off).
    /// Used to reproduce close/resume races where the old pi's exit is observed after its
    /// replacement process is already live.
    #[serde(default)]
    pub detached_hold_ms: u64,
}

/// One step after a prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// Emit a session event (or any raw record) on stdout.
    Event {
        #[serde(default)]
        delay_ms: u64,
        event: Value,
    },
    /// Emit an `extension_ui_request` and do not wait for it.
    UiRequest { request: Value },
    /// Block until the client sends an `extension_ui_response`.
    WaitResponse {
        #[serde(default = "default_timeout_ms")]
        timeout_ms: u64,
    },
    /// Terminate fake-pi with the given exit code.
    Exit { code: i32 },
}

fn default_timeout_ms() -> u64 {
    5_000
}

#[derive(Debug, thiserror::Error)]
pub enum ScenarioError {
    #[error("cannot read scenario {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid scenario {path}: {source}")]
    Json {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

impl Scenario {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ScenarioError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ScenarioError::Io {
            path: path.display().to_string(),
            source,
        })?;
        serde_json::from_str(&text).map_err(|source| ScenarioError::Json {
            path: path.display().to_string(),
            source,
        })
    }
}
