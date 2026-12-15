//! Hive-side pipeline orchestration state machine, see spec §3 UC-6 mode B, §5.2 and plan T19.
//!
//! Red skeleton: the public types and semantics are fixed here, implementations follow in T19.
//! The module must not depend on `hive-pi` (dependency direction: `hive-core` is the bottom
//! layer), therefore the reviewer `Verdict` used by orchestration lives here.

use thiserror::Error;

/// One task parsed from the planner's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanTask {
    /// 1-based task number from the plan (`1. Title` / `2) Title`).
    pub number: u32,
    /// Short task title on the numbered line.
    pub title: String,
    /// Optional indented body lines below the title, joined by `\n`.
    pub body: Option<String>,
}

/// Parsed plan plus the raw planner text it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub tasks: Vec<PlanTask>,
    pub raw: String,
}

/// Orchestration failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OrchestratorError {
    /// The planner text did not contain a numbered task list.
    #[error("plan contains no tasks")]
    NoTasks,
    /// The reviewer requested changes after `max_fix_rounds` fix rounds already ran.
    #[error("max fix rounds exceeded")]
    MaxFixRoundsExceeded,
    /// The operation is invalid for the current phase or arguments.
    #[error("invalid orchestration: {0}")]
    Invalid(String),
}

/// Primary plan contract: numbered task lines such as `1. Fix parser` or `2) Add tests`.
///
/// Leading non-task lines are ignored. Indented lines following a numbered task line are
/// collected into that task's trimmed `body` (joined with `\n`); a blank line or the next task
/// ends the body. Returns [`OrchestratorError::NoTasks`] when at least one numbered task is
/// required but none is found.
pub fn parse_plan(_text: &str) -> Result<Plan, OrchestratorError> {
    todo!("T19: parse numbered plan tasks with optional indented bodies")
}

/// Fallback parser for planner output without a numbered task list.
///
/// Tries [`parse_plan`] first. If that finds no numbered tasks, markdown headings (`## ...`) are
/// used as tasks; if there are no headings, bullet items (`- ...`, `* ...`) are used. Numbers
/// are assigned sequentially from 1. Never panics and returns an empty task list when nothing
/// matches.
pub fn parse_plan_fallback(_text: &str) -> Plan {
    todo!("T19: fallback plan parsing from markdown headings or bullet lists")
}

/// Reviewer verdict over the integrated coder round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    RequestChanges,
}

/// Orchestration limits, matching `[pipelines]` in the config (spec §8.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorConfig {
    /// Maximum number of `REQUEST_CHANGES` fix rounds, default 2.
    pub max_fix_rounds: u32,
    /// Maximum number of coders running concurrently, default 3.
    pub max_parallel_coders: u32,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        todo!("T19: default max_fix_rounds = 2, max_parallel_coders = 3")
    }
}

/// Result reported for one coder task in the current coding round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoderOutcome {
    pub task_number: u32,
    /// `true` when the coder session finished without an error; a failed coder is recorded as
    /// `ok: false` and does not abort the orchestration run.
    pub ok: bool,
    /// Coder session id, used to route fix rounds back to the same session.
    pub session_id: Option<String>,
}

/// Current phase of the orchestration state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestratorPhase {
    /// Planner session is producing the plan.
    Planning,
    /// Coders are working on the plan; `round` is 0 for the initial round and increments for
    /// every fix round.
    Coding { round: u32 },
    /// Reviewer is reviewing the completed coding round; `round` matches the coding round.
    Reviewing { round: u32 },
    /// Reviewer approved the result.
    Done,
    /// Terminal failure with a short reason.
    Failed(String),
}

/// Assignment of a fix round task to the coder session that owns the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixAssignment {
    pub task_number: u32,
    /// Session id of the coder that worked on this task in the previous coding round.
    pub session_id: String,
}

/// State machine for plan -> N coders -> reviewer -> fix rounds, see spec §3 UC-6 mode B.
#[derive(Debug)]
pub struct Orchestrator {
    // Filled in by T19; the fields are intentionally private to keep the phase transitions
    // authoritative through the methods below.
    #[allow(dead_code)]
    config: OrchestratorConfig,
    #[allow(dead_code)]
    phase: OrchestratorPhase,
    #[allow(dead_code)]
    plan: Option<Plan>,
    #[allow(dead_code)]
    outcomes: Vec<CoderOutcome>,
    #[allow(dead_code)]
    fix_assignments: Vec<FixAssignment>,
}

impl Orchestrator {
    /// Creates an orchestrator starting in [`OrchestratorPhase::Planning`].
    pub fn new(_config: OrchestratorConfig) -> Self {
        todo!("T19: create orchestrator in Planning phase")
    }

    /// Current phase.
    pub fn phase(&self) -> &OrchestratorPhase {
        todo!("T19: return current phase")
    }

    /// Resets the run to [`OrchestratorPhase::Planning`], clearing plan, outcomes and fix
    /// assignments.
    pub fn start_planning(&mut self) {
        todo!("T19: reset state to Planning")
    }

    /// Stores the parsed plan and transitions from `Planning` to `Coding { round: 0 }`.
    ///
    /// Resets per-round coder outcomes and fix assignments.
    pub fn set_plan(&mut self, _plan: Plan) {
        todo!("T19: store plan and enter Coding round 0")
    }

    /// Records the outcome of one coder task in the current coding round.
    ///
    /// Outcomes are keyed by `task_number` (a repeated task replaces the earlier outcome). A
    /// failed coder (`ok: false`) does not abort the run. Once every task in the plan has an
    /// outcome, transitions from `Coding { round }` to `Reviewing { round }`. Calls outside the
    /// `Coding` phase are ignored.
    pub fn coder_finished(&mut self, _outcome: CoderOutcome) {
        todo!("T19: record coder outcome and enter Reviewing when all tasks finished")
    }

    /// Handles the reviewer verdict for the current `Reviewing { round }` phase.
    ///
    /// - `Approve`: transitions to [`OrchestratorPhase::Done`] and returns `Ok(())`.
    /// - `RequestChanges` while `round < max_fix_rounds`: transitions to
    ///   `Coding { round + 1 }`, clears per-round coder outcomes, records a [`FixAssignment`] for
    ///   every recorded coder outcome with a `session_id` (including failed coders, reusing the
    ///   same session id), and returns `Ok(())`.
    /// - `RequestChanges` when `round >= max_fix_rounds`: sets the phase to
    ///   `Failed("max fix rounds exceeded")` and returns
    ///   [`OrchestratorError::MaxFixRoundsExceeded`].
    /// - Any other phase: returns [`OrchestratorError::Invalid`].
    pub fn on_review(&mut self, _verdict: Verdict) -> Result<(), OrchestratorError> {
        todo!("T19: apply reviewer verdict and drive fix rounds")
    }

    /// Fix assignments recorded for the current/last fix round, ordered by task number.
    ///
    /// Cleared by [`Orchestrator::start_planning`], [`Orchestrator::set_plan`] and replaced when
    /// a new fix round starts.
    pub fn fix_assignments(&self) -> &[FixAssignment] {
        todo!("T19: return fix assignments for the current/last fix round")
    }
}
