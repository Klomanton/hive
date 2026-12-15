//! Hive-side pipeline orchestration entry point, see plan T19 and spec §3 UC-6 mode B.
//!
//! Red skeleton: production wiring reuses the daemon supervisor (one pi process per orchestrated
//! role session, same `SpawnOptions`/session plumbing as regular sessions). [`run_orchestration`]
//! is the integration seam for fake-pi tests, following the same approach as
//! [`crate::DaemonOptions::pi_extra_args`]: each role's fake-pi scenario file is passed to pi via
//! `--scenario <path>` and every role session (planner, each coder, and the reviewer for each
//! review round) runs in its own pi process.

use std::path::PathBuf;

use hive_core::orchestrator::{FixAssignment, OrchestratorError, OrchestratorPhase, Verdict};

/// Fake-pi scenario file per orchestration role.
///
/// Planner and reviewer scenarios describe the assistant reply for those roles; `coders` is
/// indexed by plan task (task 1 uses `coders[0]`, task 2 uses `coders[1]`, ...). The reviewer
/// scenario is used for each review round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleScenarios {
    pub planner: PathBuf,
    pub coders: Vec<PathBuf>,
    pub reviewer: PathBuf,
}

/// Inputs of one orchestrated pipeline run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationRequest {
    /// Project directory used as `cwd` for every role session.
    pub project_dir: PathBuf,
    /// Prompt sent to the planner to produce the numbered plan.
    pub plan_prompt: String,
    /// pi binary to spawn (tests pass the fake-pi binary).
    pub pi_bin: PathBuf,
    /// Scenario files per role for the fake-pi integration seam.
    pub scenarios: RoleScenarios,
    /// Maximum number of coders allowed to run at the same time.
    pub max_parallel_coders: u32,
    /// Maximum number of `REQUEST_CHANGES` fix rounds.
    pub max_fix_rounds: u32,
}

/// Outcome of one coder task in the orchestration report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoderReport {
    pub task_number: u32,
    /// Coder session id; fix rounds must reuse this same id.
    pub session_id: String,
    /// `true` when the coder session completed successfully.
    pub ok: bool,
    /// Scenario file used for this coder (fake-pi test seam).
    pub scenario: PathBuf,
}

/// Result of one orchestrated pipeline run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationReport {
    /// Final phase of the orchestration state machine.
    pub final_phase: OrchestratorPhase,
    /// One report per planned task, including failed coders.
    pub coder_reports: Vec<CoderReport>,
    /// Peak number of coders actually running concurrently.
    pub max_concurrent_coders: u32,
    /// Last reviewer verdict, if a review ran.
    pub reviewer_verdict: Option<Verdict>,
    /// Number of fix rounds that were started after `REQUEST_CHANGES`.
    pub fix_rounds: u32,
    /// Fix assignments used in the last fix round, ordered by task number.
    pub fix_assignments: Vec<FixAssignment>,
}

/// Runs plan -> coders -> review orchestration end to end for fake-pi tests.
///
/// Parses the planner reply with [`hive_core::orchestrator::parse_plan`] (falling back to
/// [`hive_core::orchestrator::parse_plan_fallback`]), runs coders with at most
/// `max_parallel_coders` concurrent processes, records failed coders without aborting the run,
/// requests review and routes `REQUEST_CHANGES` fix rounds to the same coder sessions up to
/// `max_fix_rounds`.
pub fn run_orchestration(
    _request: &OrchestrationRequest,
) -> Result<OrchestrationReport, OrchestratorError> {
    todo!("T19: orchestrate planner, parallel coders and reviewer via the daemon supervisor")
}
