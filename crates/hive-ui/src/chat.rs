//! Chat session view model (T9).

use hive_pi::Event;

/// One committed chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

/// One tool call rendered as a card in the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCard {
    pub call_id: String,
    pub name: String,
    pub args_summary: String,
    pub is_error: bool,
    pub running: bool,
}

/// View model for a single session's chat timeline and composer state.
#[derive(Debug, Clone, Default)]
pub struct ChatModel;

impl ChatModel {
    /// Creates an empty chat model.
    pub fn new() -> Self {
        todo!("T9: create an empty chat model")
    }

    /// Folds one pi event into messages, streaming text, tool cards and flags.
    pub fn apply_event(&mut self, _event: &Event) {
        todo!("T9: fold a pi event into messages, streaming text, tool cards and flags")
    }

    /// Committed messages for the session.
    pub fn messages(&self) -> &[ChatMessage] {
        todo!("T9: return committed chat messages")
    }

    /// Live assistant text accumulated from deltas; empty when not streaming.
    pub fn streaming_text(&self) -> &str {
        todo!("T9: return the current streaming assistant text")
    }

    /// Tool cards in call order.
    pub fn tool_cards(&self) -> &[ToolCard] {
        todo!("T9: return tool cards for the session")
    }

    /// Pending `(steering, follow_up)` queue counts.
    pub fn queue_counts(&self) -> (usize, usize) {
        todo!("T9: return the steering and follow-up queue counts")
    }

    /// Whether a context compaction is in progress.
    pub fn is_compacting(&self) -> bool {
        todo!("T9: report whether context compaction is in progress")
    }

    /// Selects the model for this session.
    pub fn set_model(&mut self, _model: &str) {
        todo!("T9: select the model for this session")
    }

    /// Currently selected model.
    pub fn selected_model(&self) -> &str {
        todo!("T9: return the selected model")
    }

    /// Selects the thinking level for this session.
    pub fn set_thinking_level(&mut self, _level: &str) {
        todo!("T9: select the thinking level for this session")
    }

    /// Currently selected thinking level.
    pub fn thinking_level(&self) -> &str {
        todo!("T9: return the selected thinking level")
    }

    /// Whether a run is active and can be stopped.
    pub fn can_stop(&self) -> bool {
        todo!("T9: report whether an active run can be stopped")
    }

    /// Requests an abort of the current run.
    pub fn request_stop(&mut self) {
        todo!("T9: request an abort of the current run")
    }
}
