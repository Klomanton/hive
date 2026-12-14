//! Commands accepted by `pi --mode rpc`, whitelist v1 from spec §5.2.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One stdin command. Serializes to the pi wire shape, e.g. `{"type":"prompt","message":"hi"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Prompt {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        images: Option<Vec<Value>>,
    },
    Steer {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        images: Option<Vec<Value>>,
    },
    FollowUp {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        images: Option<Vec<Value>>,
    },
    Abort,
    GetState,
    GetMessages,
    GetSessionStats,
    #[serde(rename_all = "camelCase")]
    SetModel {
        provider: String,
        model_id: String,
    },
    GetAvailableModels,
    SetThinkingLevel {
        level: String,
    },
    SetSessionName {
        name: String,
    },
    NewSession,
}

/// Wire names of the v1 whitelist. Everything else (`bash`, `compact`, `fork`, ...) is forbidden.
pub const ALLOWED_COMMANDS: &[&str] = &[
    "prompt",
    "steer",
    "follow_up",
    "abort",
    "get_state",
    "get_messages",
    "get_session_stats",
    "set_model",
    "get_available_models",
    "set_thinking_level",
    "set_session_name",
    "new_session",
];

impl Command {
    pub fn wire_name(&self) -> &'static str {
        match self {
            Self::Prompt { .. } => "prompt",
            Self::Steer { .. } => "steer",
            Self::FollowUp { .. } => "follow_up",
            Self::Abort => "abort",
            Self::GetState => "get_state",
            Self::GetMessages => "get_messages",
            Self::GetSessionStats => "get_session_stats",
            Self::SetModel { .. } => "set_model",
            Self::GetAvailableModels => "get_available_models",
            Self::SetThinkingLevel { .. } => "set_thinking_level",
            Self::SetSessionName { .. } => "set_session_name",
            Self::NewSession => "new_session",
        }
    }

    pub fn prompt(message: impl Into<String>) -> Self {
        Self::Prompt {
            message: message.into(),
            images: None,
        }
    }

    pub fn set_model(provider: impl Into<String>, model_id: impl Into<String>) -> Self {
        Self::SetModel {
            provider: provider.into(),
            model_id: model_id.into(),
        }
    }

    pub fn set_thinking_level(level: impl Into<String>) -> Self {
        Self::SetThinkingLevel {
            level: level.into(),
        }
    }

    pub fn set_session_name(name: impl Into<String>) -> Self {
        Self::SetSessionName { name: name.into() }
    }
}
