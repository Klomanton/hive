//! Pipeline inside pi: planner presets, `subagent` tool-call steps and the reviewer verdict
//! (plan T18, spec §3 UC-6 mode A, §5.2–5.3).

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
pub fn extract_verdict(_text: &str) -> Option<Verdict> {
    todo!("T18: parse the last VERDICT: APPROVE / VERDICT: REQUEST_CHANGES line")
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
        todo!("T18: create an empty pipeline run")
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
    pub fn apply_event(&mut self, _event: &Event) {
        todo!("T18: fold pi events into pipeline steps and the reviewer verdict")
    }

    /// Rebuilds a run from a session's event stream.
    pub fn from_events(_events: &[Event]) -> Self {
        todo!("T18: rebuild a pipeline run from an event stream")
    }
}

/// CLI arguments selecting a planner preset for a pipeline-inside-pi session.
///
/// Known presets (`planner`, `planner-zai`) return `["--preset", preset]`; an unknown preset
/// returns an empty vector.
pub fn preset_args(_preset: &str) -> Vec<String> {
    todo!("T18: build `--preset <name>` arguments for known planner presets")
}
