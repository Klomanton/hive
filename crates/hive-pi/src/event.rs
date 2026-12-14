//! Session events emitted by pi, see spec §5.3 and pi `json.md`.
//!
//! Unknown event types are accepted as [`Event::Unknown`] so that a newer pi does not break the
//! parser (forward compatibility).

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    AgentStart,
    #[serde(rename_all = "camelCase")]
    AgentEnd {
        #[serde(default)]
        messages: Vec<Value>,
        #[serde(default)]
        will_retry: bool,
    },
    AgentSettled {
        #[serde(default)]
        aborted: bool,
    },
    TurnStart,
    #[serde(rename_all = "camelCase")]
    TurnEnd {
        message: Value,
        #[serde(default)]
        tool_results: Vec<Value>,
    },
    MessageStart {
        message: Value,
    },
    #[serde(rename_all = "camelCase")]
    MessageUpdate {
        assistant_message_event: Value,
        #[serde(default)]
        usage: Value,
    },
    MessageEnd {
        message: Value,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionStart {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        args: Value,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionUpdate {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        partial_result: Value,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionEnd {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        result: Value,
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        duration_ms: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    QueueUpdate {
        #[serde(default)]
        steering: Vec<Value>,
        #[serde(default)]
        follow_up: Vec<Value>,
    },
    CompactionStart {
        #[serde(default)]
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    CompactionEnd {
        #[serde(default)]
        reason: String,
        #[serde(default)]
        result: Option<Value>,
        #[serde(default)]
        aborted: bool,
        #[serde(default)]
        will_retry: bool,
        #[serde(default)]
        error_message: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    AutoRetryStart {
        #[serde(default)]
        attempt: u32,
        #[serde(default)]
        max_attempts: u32,
        #[serde(default)]
        delay_ms: u64,
        #[serde(default)]
        error_message: String,
    },
    #[serde(rename_all = "camelCase")]
    AutoRetryEnd {
        #[serde(default)]
        success: bool,
        #[serde(default)]
        attempt: u32,
        #[serde(default)]
        final_error: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SummarizationRetryScheduled {
        #[serde(default)]
        attempt: u32,
        #[serde(default)]
        max_attempts: u32,
        #[serde(default)]
        delay_ms: u64,
        #[serde(default)]
        error_message: String,
    },
    SummarizationRetryAttemptStart {
        #[serde(default)]
        source: String,
        #[serde(default)]
        reason: Option<String>,
    },
    SummarizationRetryFinished,
    #[serde(rename_all = "camelCase")]
    SessionInfoChanged {
        #[serde(default)]
        name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ThinkingLevelChanged {
        level: String,
    },
    /// An event this build does not know yet; it is ignored by the state machine.
    #[serde(other)]
    Unknown,
}

impl Event {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AgentStart => "agent_start",
            Self::AgentEnd { .. } => "agent_end",
            Self::AgentSettled { .. } => "agent_settled",
            Self::TurnStart => "turn_start",
            Self::TurnEnd { .. } => "turn_end",
            Self::MessageStart { .. } => "message_start",
            Self::MessageUpdate { .. } => "message_update",
            Self::MessageEnd { .. } => "message_end",
            Self::ToolExecutionStart { .. } => "tool_execution_start",
            Self::ToolExecutionUpdate { .. } => "tool_execution_update",
            Self::ToolExecutionEnd { .. } => "tool_execution_end",
            Self::QueueUpdate { .. } => "queue_update",
            Self::CompactionStart { .. } => "compaction_start",
            Self::CompactionEnd { .. } => "compaction_end",
            Self::AutoRetryStart { .. } => "auto_retry_start",
            Self::AutoRetryEnd { .. } => "auto_retry_end",
            Self::SummarizationRetryScheduled { .. } => "summarization_retry_scheduled",
            Self::SummarizationRetryAttemptStart { .. } => "summarization_retry_attempt_start",
            Self::SummarizationRetryFinished => "summarization_retry_finished",
            Self::SessionInfoChanged { .. } => "session_info_changed",
            Self::ThinkingLevelChanged { .. } => "thinking_level_changed",
            Self::Unknown => "unknown",
        }
    }

    /// `agent_settled` is the terminal event of one run; `agent_end` is not.
    pub fn is_settled(&self) -> bool {
        matches!(self, Self::AgentSettled { .. })
    }

    /// Text delta of a streaming assistant message, if this is a `text_delta` update.
    pub fn text_delta(&self) -> Option<&str> {
        let Self::MessageUpdate {
            assistant_message_event,
            ..
        } = self
        else {
            return None;
        };
        if assistant_message_event.get("type")?.as_str()? != "text_delta" {
            return None;
        }
        assistant_message_event.get("delta")?.as_str()
    }
}
