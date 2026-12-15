//! Chat session view model (T9).

use hive_core::SessionState;
use hive_pi::Event;
use iced::widget::markdown;
use serde_json::Value;

/// Placeholder marker inserted for an image content part.
const IMAGE_PLACEHOLDER: &str = "[image]";

/// One committed chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

/// Identity of a committed message used to suppress replayed duplicates.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MessageIdentity {
    role: String,
    text: String,
    timestamp: Option<String>,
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

/// Indicator entries in the chronological chat timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineIndicator {
    /// Context compaction is in progress.
    Compacting,
}

/// One entry in the chronological chat timeline (spec §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineEntry {
    /// Index into [`ChatModel::messages`].
    Message(usize),
    /// Index into [`ChatModel::tool_cards`].
    ToolCard(usize),
    /// Transient indicator rendered in arrival order.
    Indicator(TimelineIndicator),
}

/// View model for a single session's chat timeline and composer state.
#[derive(Debug, Clone, Default)]
pub struct ChatModel {
    messages: Vec<ChatMessage>,
    message_markdown: Vec<Vec<markdown::Item>>,
    message_identities: Vec<MessageIdentity>,
    streaming_text: String,
    streaming_markdown: Vec<markdown::Item>,
    tool_cards: Vec<ToolCard>,
    timeline: Vec<TimelineEntry>,
    queue_counts: (usize, usize),
    is_compacting: bool,
    selected_model: String,
    thinking_level: String,
    running: bool,
    stop_requested: bool,
}

impl ChatModel {
    /// Creates an empty chat model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Folds one pi event into messages, streaming text, tool cards and flags.
    pub fn apply_event(&mut self, event: &Event) {
        match event {
            Event::MessageEnd { message } => {
                let role = message
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("assistant")
                    .to_owned();
                let text = message_text(message.get("content"));
                let timestamp = message_timestamp(message);
                self.commit_message(role, text, timestamp);
                self.streaming_text.clear();
                self.streaming_markdown.clear();
            }
            Event::MessageUpdate {
                assistant_message_event,
                ..
            } => match assistant_message_event.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    if let Some(delta) =
                        assistant_message_event.get("delta").and_then(Value::as_str)
                    {
                        self.streaming_text.push_str(delta);
                        self.streaming_markdown = markdown::parse(&self.streaming_text).collect();
                    }
                }
                Some("text_end") => {
                    self.streaming_text = assistant_message_event
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    self.streaming_markdown = markdown::parse(&self.streaming_text).collect();
                }
                _ => {}
            },
            Event::ToolExecutionStart {
                tool_call_id,
                tool_name,
                args,
                ..
            } => {
                let card = ToolCard {
                    call_id: tool_call_id.clone(),
                    name: tool_name.clone(),
                    args_summary: summarize_args(args),
                    is_error: false,
                    running: true,
                };
                if let Some(existing) = self
                    .tool_cards
                    .iter_mut()
                    .find(|card| card.call_id == *tool_call_id)
                {
                    *existing = card;
                } else {
                    let index = self.tool_cards.len();
                    self.tool_cards.push(card);
                    self.timeline.push(TimelineEntry::ToolCard(index));
                }
            }
            Event::ToolExecutionEnd {
                tool_call_id,
                tool_name,
                is_error,
                ..
            } => {
                if let Some(card) = self
                    .tool_cards
                    .iter_mut()
                    .find(|card| card.call_id == *tool_call_id)
                {
                    card.running = false;
                    card.is_error = *is_error;
                } else {
                    let index = self.tool_cards.len();
                    self.tool_cards.push(ToolCard {
                        call_id: tool_call_id.clone(),
                        name: tool_name.clone(),
                        args_summary: String::new(),
                        is_error: *is_error,
                        running: false,
                    });
                    self.timeline.push(TimelineEntry::ToolCard(index));
                }
            }
            Event::QueueUpdate {
                steering,
                follow_up,
            } => {
                self.queue_counts = (steering.len(), follow_up.len());
            }
            Event::CompactionStart { .. } => {
                self.is_compacting = true;
                if !self.timeline.iter().any(|entry| {
                    matches!(
                        entry,
                        TimelineEntry::Indicator(TimelineIndicator::Compacting)
                    )
                }) {
                    self.timeline
                        .push(TimelineEntry::Indicator(TimelineIndicator::Compacting));
                }
            }
            Event::CompactionEnd { .. } => {
                self.is_compacting = false;
                self.timeline.retain(|entry| {
                    !matches!(
                        entry,
                        TimelineEntry::Indicator(TimelineIndicator::Compacting)
                    )
                });
            }
            Event::ThinkingLevelChanged { level } => {
                self.thinking_level = level.clone();
            }
            Event::AgentStart => {
                self.running = true;
                self.stop_requested = false;
            }
            Event::AgentSettled { .. } => {
                self.running = false;
                self.stop_requested = false;
                self.streaming_text.clear();
                self.streaming_markdown.clear();
            }
            // `MessageStart` and `TurnEnd` carry the same message as `MessageEnd`; committing
            // only on `MessageEnd` keeps the authoritative message from being added twice.
            _ => {}
        }
    }

    /// Loads committed messages restored from a pi session file, replacing the timeline.
    ///
    /// Accepts pi `AgentMessage` JSON values (`role` plus `content` string or parts); image parts
    /// become a visible `[image]` marker. Streaming text is cleared.
    pub fn load_history(&mut self, messages: &[Value]) {
        self.messages.clear();
        self.message_markdown.clear();
        self.message_identities.clear();
        self.streaming_text.clear();
        self.streaming_markdown.clear();
        self.tool_cards.clear();
        self.timeline.clear();
        for message in messages {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("assistant")
                .to_owned();
            let text = message_text(message.get("content"));
            let timestamp = message_timestamp(message);
            self.commit_message(role, text, timestamp);
        }
    }

    /// Commits one message unless an identical duplicate is already present.
    ///
    /// Messages carrying a pi `timestamp` are deduped by full identity `(role, text, timestamp)`
    /// anywhere in the timeline, so legitimate messages with different timestamps are kept.
    /// Without a timestamp only a consecutive identical `(role, text)` commit is suppressed.
    fn commit_message(&mut self, role: String, text: String, timestamp: Option<String>) {
        let identity = MessageIdentity {
            role: role.clone(),
            text: text.clone(),
            timestamp,
        };
        let duplicate = match &identity.timestamp {
            Some(_) => self.message_identities.contains(&identity),
            None => self.message_identities.last().is_some_and(|last| {
                last.role == identity.role && last.text == identity.text && last.timestamp.is_none()
            }),
        };
        if duplicate {
            return;
        }
        let items: Vec<markdown::Item> = markdown::parse(&text).collect();
        let index = self.messages.len();
        self.messages.push(ChatMessage { role, text });
        self.message_markdown.push(items);
        self.message_identities.push(identity);
        self.timeline.push(TimelineEntry::Message(index));
    }

    /// Committed messages for the session.
    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// Parsed markdown items parallel to [`ChatModel::messages`].
    pub(crate) fn message_markdown(&self) -> &[Vec<markdown::Item>] {
        &self.message_markdown
    }

    /// Live assistant text accumulated from deltas; empty when not streaming.
    pub fn streaming_text(&self) -> &str {
        &self.streaming_text
    }

    /// Parsed markdown items of the live streaming text.
    pub(crate) fn streaming_markdown(&self) -> &[markdown::Item] {
        &self.streaming_markdown
    }

    /// Tool cards in call order.
    pub fn tool_cards(&self) -> &[ToolCard] {
        &self.tool_cards
    }

    /// Chronological timeline entries in arrival order.
    pub fn timeline(&self) -> &[TimelineEntry] {
        &self.timeline
    }

    /// Pending `(steering, follow_up)` queue counts.
    pub fn queue_counts(&self) -> (usize, usize) {
        self.queue_counts
    }

    /// Whether a context compaction is in progress.
    pub fn is_compacting(&self) -> bool {
        self.is_compacting
    }

    /// Selects the model for this session.
    pub fn set_model(&mut self, model: &str) {
        self.selected_model = model.to_owned();
    }

    /// Currently selected model.
    pub fn selected_model(&self) -> &str {
        &self.selected_model
    }

    /// Selects the thinking level for this session.
    pub fn set_thinking_level(&mut self, level: &str) {
        self.thinking_level = level.to_owned();
    }

    /// Currently selected thinking level.
    pub fn thinking_level(&self) -> &str {
        &self.thinking_level
    }

    /// Whether a run is active and can be stopped.
    pub fn can_stop(&self) -> bool {
        self.running
    }

    /// Whether an abort has already been requested for the active run.
    pub fn stop_requested(&self) -> bool {
        self.stop_requested
    }

    /// Requests an abort of the current run.
    pub fn request_stop(&mut self) {
        if self.running {
            self.stop_requested = true;
        }
    }

    /// Synchronizes the run state with a daemon `session.state` value (spec §7).
    ///
    /// `running`, `waiting_user` and `compacting` are active runs that can be stopped; any other
    /// state settles the chat, clears a pending stop request and discards live streaming text so
    /// it cannot stick when no `message_end` follows.
    pub fn apply_session_state(&mut self, state: SessionState) {
        let active = matches!(
            state,
            SessionState::Running | SessionState::WaitingUser | SessionState::Compacting
        );
        if active {
            if !self.running {
                self.stop_requested = false;
            }
            self.running = true;
        } else {
            self.running = false;
            self.stop_requested = false;
            self.streaming_text.clear();
            self.streaming_markdown.clear();
        }
    }
}

/// Extracts a normalized pi message `timestamp`, when present.
fn message_timestamp(message: &Value) -> Option<String> {
    match message.get("timestamp") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(value) => Some(value.to_string()),
    }
}

/// Extracts display text from a pi message `content` value.
///
/// Content may be a plain string or an array of parts. Text parts are joined verbatim so inline
/// code and markdown survive; image parts become a visible `[image]` placeholder marker.
fn message_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => {
            let mut segments = Vec::new();
            for part in parts {
                match part {
                    Value::String(text) => segments.push(text.clone()),
                    Value::Object(_) => {
                        let kind = part.get("type").and_then(Value::as_str).unwrap_or("");
                        match kind {
                            "text" => {
                                if let Some(text) = part.get("text").and_then(Value::as_str) {
                                    segments.push(text.to_owned());
                                }
                            }
                            "image" => segments.push(IMAGE_PLACEHOLDER.to_owned()),
                            _ => {
                                if let Some(text) = part.get("text").and_then(Value::as_str) {
                                    segments.push(text.to_owned());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            segments.join("\n")
        }
        Some(Value::Null) | None => String::new(),
        Some(other) => other.as_str().map(str::to_owned).unwrap_or_default(),
    }
}

/// Builds a short one-line summary of tool call arguments.
fn summarize_args(args: &Value) -> String {
    let raw = match args {
        Value::Null => return String::new(),
        Value::String(text) => text.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    const MAX_CHARS: usize = 120;
    if raw.chars().count() <= MAX_CHARS {
        raw
    } else {
        let mut summary: String = raw.chars().take(MAX_CHARS).collect();
        summary.push_str("...");
        summary
    }
}
