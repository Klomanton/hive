//! Hive-side pipeline orchestration state machine, see spec §3 UC-6 mode B, §5.2 and plan T19.
//!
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

/// Parses one numbered task line (`N. Title` or `N) Title`, optional leading whitespace).
fn parse_task_line(line: &str) -> Option<(u32, String)> {
    let trimmed = line.trim_start();
    let (digit_end, _) = trimmed
        .char_indices()
        .find(|(_, ch)| !ch.is_ascii_digit())?;
    if digit_end == 0 {
        return None;
    }
    let number: u32 = trimmed[..digit_end].parse().ok()?;
    let rest = &trimmed[digit_end..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if rest.chars().next().is_some_and(|ch| !ch.is_whitespace()) {
        return None;
    }
    Some((number, rest.trim().to_owned()))
}

/// Primary plan contract: numbered task lines such as `1. Fix parser` or `2) Add tests`.
///
/// Leading non-task lines are ignored. Indented lines following a numbered task line are
/// collected into that task's trimmed `body` (joined with `\n`); a blank line or the next task
/// ends the body. Returns [`OrchestratorError::NoTasks`] when at least one numbered task is
/// required but none is found.
pub fn parse_plan(text: &str) -> Result<Plan, OrchestratorError> {
    let mut tasks: Vec<PlanTask> = Vec::new();
    let mut current: Option<usize> = None;

    for line in text.lines() {
        if let Some((number, title)) = parse_task_line(line) {
            tasks.push(PlanTask {
                number,
                title,
                body: None,
            });
            current = Some(tasks.len() - 1);
            continue;
        }
        if line.trim().is_empty() {
            current = None;
            continue;
        }
        let is_indented = line.chars().next().is_some_and(|ch| ch.is_whitespace());
        if is_indented {
            if let Some(index) = current {
                if let Some(task) = tasks.get_mut(index) {
                    let body_line = line.trim();
                    match &mut task.body {
                        Some(body) => {
                            body.push('\n');
                            body.push_str(body_line);
                        }
                        None => task.body = Some(body_line.to_owned()),
                    }
                }
            }
        } else {
            current = None;
        }
    }

    if tasks.is_empty() {
        Err(OrchestratorError::NoTasks)
    } else {
        Ok(Plan {
            tasks,
            raw: text.to_owned(),
        })
    }
}

/// Fallback parser for planner output without a numbered task list.
///
/// Tries [`parse_plan`] first. If that finds no numbered tasks, markdown headings (`## ...`) are
/// used as tasks; if there are no headings, bullet items (`- ...`, `* ...`) are used. Numbers
/// are assigned sequentially from 1. Never panics and returns an empty task list when nothing
/// matches.
pub fn parse_plan_fallback(text: &str) -> Plan {
    if let Ok(plan) = parse_plan(text) {
        return plan;
    }

    let mut headings: Vec<PlanTask> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') {
            continue;
        }
        let title = trimmed.trim_start_matches('#').trim();
        if title.is_empty() {
            continue;
        }
        let number = headings.len() as u32 + 1;
        headings.push(PlanTask {
            number,
            title: title.to_owned(),
            body: None,
        });
    }
    if !headings.is_empty() {
        return Plan {
            tasks: headings,
            raw: text.to_owned(),
        };
    }

    let mut bullets: Vec<PlanTask> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        else {
            continue;
        };
        let title = rest.trim();
        if title.is_empty() {
            continue;
        }
        let number = bullets.len() as u32 + 1;
        bullets.push(PlanTask {
            number,
            title: title.to_owned(),
            body: None,
        });
    }
    Plan {
        tasks: bullets,
        raw: text.to_owned(),
    }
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
        Self {
            max_fix_rounds: 2,
            max_parallel_coders: 3,
        }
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
    // Private to keep the phase transitions authoritative through the methods below.
    config: OrchestratorConfig,
    phase: OrchestratorPhase,
    plan: Option<Plan>,
    outcomes: Vec<CoderOutcome>,
    fix_assignments: Vec<FixAssignment>,
}

impl Orchestrator {
    /// Creates an orchestrator starting in [`OrchestratorPhase::Planning`].
    pub fn new(config: OrchestratorConfig) -> Self {
        Self {
            config,
            phase: OrchestratorPhase::Planning,
            plan: None,
            outcomes: Vec::new(),
            fix_assignments: Vec::new(),
        }
    }

    /// Current phase.
    pub fn phase(&self) -> &OrchestratorPhase {
        &self.phase
    }

    /// Resets the run to [`OrchestratorPhase::Planning`], clearing plan, outcomes and fix
    /// assignments.
    pub fn start_planning(&mut self) {
        self.phase = OrchestratorPhase::Planning;
        self.plan = None;
        self.outcomes.clear();
        self.fix_assignments.clear();
    }

    /// Stores the parsed plan and transitions from `Planning` to `Coding { round: 0 }`.
    ///
    /// Resets per-round coder outcomes and fix assignments.
    pub fn set_plan(&mut self, plan: Plan) {
        self.plan = Some(plan);
        self.outcomes.clear();
        self.fix_assignments.clear();
        self.phase = OrchestratorPhase::Coding { round: 0 };
    }

    /// Records the outcome of one coder task in the current coding round.
    ///
    /// Outcomes are keyed by `task_number` (a repeated task replaces the earlier outcome). A
    /// failed coder (`ok: false`) does not abort the run. Once every task in the plan has an
    /// outcome, transitions from `Coding { round }` to `Reviewing { round }`. Calls outside the
    /// `Coding` phase are ignored.
    pub fn coder_finished(&mut self, outcome: CoderOutcome) {
        let round = match &self.phase {
            OrchestratorPhase::Coding { round } => *round,
            _ => return,
        };

        if let Some(existing) = self
            .outcomes
            .iter_mut()
            .find(|recorded| recorded.task_number == outcome.task_number)
        {
            *existing = outcome;
        } else {
            self.outcomes.push(outcome);
        }

        let all_finished = self.plan.as_ref().is_some_and(|plan| {
            plan.tasks.iter().all(|task| {
                self.outcomes
                    .iter()
                    .any(|recorded| recorded.task_number == task.number)
            })
        });
        if all_finished {
            self.phase = OrchestratorPhase::Reviewing { round };
        }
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
    pub fn on_review(&mut self, verdict: Verdict) -> Result<(), OrchestratorError> {
        let round = match &self.phase {
            OrchestratorPhase::Reviewing { round } => *round,
            _ => {
                return Err(OrchestratorError::Invalid(format!(
                    "review verdict in phase {:?}",
                    self.phase
                )));
            }
        };

        match verdict {
            Verdict::Approve => {
                self.phase = OrchestratorPhase::Done;
                Ok(())
            }
            Verdict::RequestChanges => {
                if round < self.config.max_fix_rounds {
                    let mut assignments: Vec<FixAssignment> = self
                        .outcomes
                        .iter()
                        .filter_map(|recorded| {
                            recorded
                                .session_id
                                .as_ref()
                                .map(|session_id| FixAssignment {
                                    task_number: recorded.task_number,
                                    session_id: session_id.clone(),
                                })
                        })
                        .collect();
                    assignments.sort_by_key(|assignment| assignment.task_number);
                    self.fix_assignments = assignments;
                    self.outcomes.clear();
                    self.phase = OrchestratorPhase::Coding { round: round + 1 };
                    Ok(())
                } else {
                    self.phase = OrchestratorPhase::Failed("max fix rounds exceeded".to_owned());
                    Err(OrchestratorError::MaxFixRoundsExceeded)
                }
            }
        }
    }

    /// Fix assignments recorded for the current/last fix round, ordered by task number.
    ///
    /// Cleared by [`Orchestrator::start_planning`], [`Orchestrator::set_plan`] and replaced when
    /// a new fix round starts.
    pub fn fix_assignments(&self) -> &[FixAssignment] {
        &self.fix_assignments
    }
}
