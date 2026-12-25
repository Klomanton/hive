//! Pipeline inside pi: planner presets, `subagent` tool-call steps and the reviewer verdict
//! (plan T18, spec §3 UC-6 mode A, §5.2–5.3).

use serde_json::Value;

use crate::event::Event;

/// Final reviewer verdict parsed from assistant text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    RequestChanges,
}

/// Scans lines of `text` for `VERDICT: APPROVE` or `VERDICT: REQUEST_CHANGES`.
///
/// Leading/trailing whitespace around the line, the `VERDICT` keyword and the verdict word is
/// ignored; the verdict word is matched case-insensitively and trailing text after it is ignored.
/// Unrelated lines are skipped. When several verdict lines are present, the last one wins.
pub fn extract_verdict(text: &str) -> Option<Verdict> {
    let mut verdict = None;
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = strip_verdict_prefix(line) else {
            continue;
        };
        let word: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        match word.to_ascii_lowercase().as_str() {
            "approve" => verdict = Some(Verdict::Approve),
            "request_changes" => verdict = Some(Verdict::RequestChanges),
            _ => {}
        }
    }
    verdict
}

fn strip_verdict_prefix(line: &str) -> Option<&str> {
    let prefix = line.get(..8)?;
    if !prefix.eq_ignore_ascii_case("verdict:") {
        return None;
    }
    line.get(8..)
}

/// State of one pipeline step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Failed,
}

/// One `subagent` tool call rendered as a step of the pipeline stepper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineStep {
    pub index: usize,
    pub tool_call_id: String,
    /// `args.agent` of the `subagent` tool call, when present.
    pub agent: Option<String>,
    /// `args.title` of the `subagent` tool call, when present.
    pub title: Option<String>,
    pub status: StepStatus,
}

/// Pipeline progress reconstructed from a pi session's events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PipelineRun {
    pub steps: Vec<PipelineStep>,
    pub verdict: Option<Verdict>,
}

impl PipelineRun {
    /// Creates an empty pipeline run with no steps and no verdict.
    pub fn new() -> Self {
        Self::default()
    }

    /// Folds one pi event into the run.
    ///
    /// - `tool_execution_start` with `tool_name == "subagent"` pushes a `Running` step; `agent`
    ///   and `title` are read from the event `args` (`args.agent`, `args.title`) when they are
    ///   string values.
    /// - `tool_execution_end` marks the step with the matching `tool_call_id` as `Done`, or
    ///   `Failed` when `is_error` is true.
    /// - `message_end` of an assistant message scans its text content for a verdict via
    ///   [`extract_verdict`]; `message_end` is the authoritative text. Streaming
    ///   `message_update` `text_delta` events may be accumulated as a fallback, but the verdict
    ///   is committed from `message_end`.
    pub fn apply_event(&mut self, event: &Event) {
        match event {
            Event::ToolExecutionStart {
                tool_call_id,
                tool_name,
                args,
            } if tool_name == "subagent" => {
                self.steps.push(PipelineStep {
                    index: self.steps.len(),
                    tool_call_id: tool_call_id.clone(),
                    agent: string_arg(args, "agent"),
                    title: string_arg(args, "title"),
                    status: StepStatus::Running,
                });
            }
            Event::ToolExecutionEnd {
                tool_call_id,
                is_error,
                ..
            } => {
                if let Some(step) = self
                    .steps
                    .iter_mut()
                    .find(|step| step.tool_call_id == *tool_call_id)
                {
                    step.status = if *is_error {
                        StepStatus::Failed
                    } else {
                        StepStatus::Done
                    };
                }
            }
            Event::MessageEnd { message } => {
                if message.get("role").and_then(Value::as_str) != Some("assistant") {
                    return;
                }
                if let Some(verdict) = extract_verdict(&message_text(message)) {
                    self.verdict = Some(verdict);
                }
            }
            _ => {}
        }
    }

    /// Rebuilds a run from a session's event stream.
    pub fn from_events(events: &[Event]) -> Self {
        let mut run = Self::new();
        for event in events {
            run.apply_event(event);
        }
        run
    }
}

fn string_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn message_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => {
            let mut text = String::new();
            for part in parts {
                if part.get("type").and_then(Value::as_str) != Some("text") {
                    continue;
                }
                if let Some(part_text) = part.get("text").and_then(Value::as_str) {
                    text.push_str(part_text);
                    text.push('\n');
                }
            }
            text
        }
        _ => String::new(),
    }
}

/// CLI arguments selecting a planner preset for a pipeline-inside-pi session.
///
/// Known presets (`planner`, `planner-zai`) return `["--preset", preset]`; an unknown preset
/// returns an empty vector.
pub fn preset_args(preset: &str) -> Vec<String> {
    match preset {
        "planner" | "planner-zai" => vec!["--preset".to_owned(), preset.to_owned()],
        _ => Vec::new(),
    }
}
