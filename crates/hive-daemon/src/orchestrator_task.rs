//! Hive-side pipeline orchestration entry point, see plan T19 and spec §3 UC-6 mode B.
//!
//! Production wiring reuses the daemon supervisor (one pi process per orchestrated role session,
//! same `SpawnOptions`/session plumbing as regular sessions). [`run_orchestration`] is the
//! integration seam for fake-pi tests, following the same approach as
//! [`crate::DaemonOptions::pi_extra_args`]: each role's fake-pi scenario file is passed to pi via
//! `--scenario <path>` and every role session (planner, each coder, and the reviewer for each
//! review round) runs in its own pi process.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use hive_core::orchestrator::{
    parse_plan, parse_plan_fallback, CoderOutcome, FixAssignment, Orchestrator, OrchestratorConfig,
    OrchestratorError, OrchestratorPhase, PlanTask, Verdict,
};
use hive_pi::pipeline_inside::{extract_verdict, Verdict as PiVerdict};
use hive_pi::{Command, Event, PiClient, PiError, SpawnOptions};
use serde_json::Value;

/// Counter making role session ids unique across orchestration runs in the same process.
static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(1);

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

/// Assistant reply text collected until `agent_settled`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RoleReply {
    text: String,
}

/// One planned task plus the coder session/scenario assigned to it.
#[derive(Debug, Clone)]
struct TaskSpec {
    task_number: u32,
    title: String,
    session_id: String,
    scenario: PathBuf,
}

/// One coder prompt run (initial task or fix round) in the worker pool.
#[derive(Debug, Clone)]
struct CoderJob {
    task_number: u32,
    session_id: String,
    scenario: PathBuf,
    prompt: String,
}

/// Result of one coder job, in the shape needed for the report and state machine.
#[derive(Debug, Clone)]
struct CoderRoundResult {
    task_number: u32,
    session_id: String,
    ok: bool,
    scenario: PathBuf,
}

/// Locks a mutex without panicking on poisoning (worker threads never panic in locked regions,
/// this is only defensive paranoia).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Extracts assistant text from a `message_end` message: `content` is either a plain string or
/// an array of `{"type": "text", "text": "..."}` parts.
fn extract_message_text(message: &Value) -> String {
    let Some(content) = message.get("content") else {
        return String::new();
    };
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let Some(parts) = content.as_array() else {
        return String::new();
    };
    let mut text = String::new();
    for part in parts {
        if part.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        if let Some(piece) = part.get("text").and_then(Value::as_str) {
            text.push_str(piece);
        }
    }
    text
}

/// Drives one pi process for a single role session: spawns it with the role's fake-pi scenario,
/// sends `prompt`, collects assistant text until `agent_settled` and always reaps the child.
///
/// A stream that ends before `agent_settled` (for example the `crash` scenario exiting the
/// process) is treated as a failure.
fn run_prompt(
    pi_bin: &Path,
    cwd: &Path,
    session_id: &str,
    scenario: &Path,
    prompt: &str,
) -> Result<RoleReply, PiError> {
    let options = SpawnOptions {
        binary: pi_bin.to_path_buf(),
        cwd: cwd.to_path_buf(),
        session_id: Some(session_id.to_owned()),
        extra_args: vec![
            "--scenario".to_owned(),
            scenario.to_string_lossy().into_owned(),
        ],
        ..SpawnOptions::default()
    };
    let mut client = PiClient::spawn(&options)?;
    let result = prompt_session(&mut client, prompt);
    match result {
        Ok(reply) => {
            // Orderly shutdown: closing stdin makes pi exit, and `wait` reaps the child.
            let _ = client.shutdown();
            Ok(reply)
        }
        Err(err) => {
            // Failure (including a crashed child): make sure the process is gone and reaped.
            let _ = client.kill();
            let _ = client.shutdown();
            Err(err)
        }
    }
}

/// Prompt exchange on an already spawned client, reading until `agent_settled`.
fn prompt_session(client: &mut PiClient, prompt: &str) -> Result<RoleReply, PiError> {
    client.request(Command::prompt(prompt))?;
    // Join multiple assistant messages with newlines so line-based parsers (plan, verdict) keep
    // their line boundaries.
    let mut assistant_messages: Vec<String> = Vec::new();
    loop {
        match client.next_event()? {
            None => return Err(PiError::NotRunning),
            Some(Event::AgentSettled { .. }) => {
                return Ok(RoleReply {
                    text: assistant_messages.join("\n"),
                });
            }
            Some(Event::MessageEnd { message }) => {
                if message.get("role").and_then(Value::as_str) == Some("assistant") {
                    assistant_messages.push(extract_message_text(&message));
                }
            }
            Some(_) => {}
        }
    }
}

/// Builds the initial coder prompt for one planned task.
fn initial_coder_prompt(task: &PlanTask) -> String {
    let mut prompt = format!("Implement task {}: {}", task.number, task.title);
    if let Some(body) = &task.body {
        prompt.push('\n');
        prompt.push_str(body);
    }
    prompt
}

/// Builds the fix prompt for one fix assignment, including task details and reviewer feedback.
fn fix_coder_prompt(task: &PlanTask, round: u32, feedback: &str) -> String {
    let mut prompt = format!(
        "Fix round {round} for task {}: {}\nReviewer feedback:\n{feedback}\n",
        task.number, task.title
    );
    if let Some(body) = &task.body {
        prompt.push('\n');
        prompt.push_str(body);
        prompt.push('\n');
    }
    prompt.push_str("Apply the requested changes to this task.\n");
    prompt
}

/// Runs coder jobs with at most `max_parallel` pi processes in flight.
///
/// Peak concurrency is counted at dispatch time: a worker increments the in-flight counter when
/// it takes a job from the queue (before spawning the process) and decrements it once the job
/// finished, so a round of N tasks with a limit of N reports peak N.
fn run_coder_round(
    request: &OrchestrationRequest,
    jobs: Vec<CoderJob>,
    max_parallel: u32,
) -> (Vec<CoderRoundResult>, u32) {
    let queue: Mutex<Vec<CoderJob>> = Mutex::new(jobs);
    let results: Mutex<Vec<CoderRoundResult>> = Mutex::new(Vec::new());
    let in_flight = AtomicU32::new(0);
    let peak = AtomicU32::new(0);

    let worker_count = (max_parallel.max(1) as usize).min(lock(&queue).len());
    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let queue = &queue;
            let results = &results;
            let in_flight = &in_flight;
            let peak = &peak;
            scope.spawn(move || loop {
                let Some(job) = lock(queue).pop() else {
                    break;
                };
                let current = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(current, Ordering::SeqCst);

                let ok = run_prompt(
                    &request.pi_bin,
                    &request.project_dir,
                    &job.session_id,
                    &job.scenario,
                    &job.prompt,
                )
                .is_ok();

                in_flight.fetch_sub(1, Ordering::SeqCst);
                lock(results).push(CoderRoundResult {
                    task_number: job.task_number,
                    session_id: job.session_id,
                    ok,
                    scenario: job.scenario,
                });
            });
        }
    });

    let mut results = lock(&results).clone();
    results.sort_by_key(|result| result.task_number);
    (results, peak.load(Ordering::SeqCst))
}

/// Builds the reviewer prompt with the plan summary and per-task coder statuses.
fn reviewer_prompt(tasks: &[TaskSpec], reports: &[CoderReport]) -> String {
    let mut prompt = String::from("Review the integrated changes.\n\nPlan:\n");
    for task in tasks {
        let status = reports
            .iter()
            .find(|report| report.task_number == task.task_number)
            .map(|report| if report.ok { "done" } else { "failed" })
            .unwrap_or("unknown");
        prompt.push_str(&format!(
            "{}. {} ({status})\n",
            task.task_number, task.title
        ));
    }
    prompt.push_str("\nFinish with `VERDICT: APPROVE` or `VERDICT: REQUEST_CHANGES`.\n");
    prompt
}

/// Records coder round results into the state machine and returns the updated report entries.
fn record_coder_round(
    orchestrator: &mut Orchestrator,
    reports: &mut Vec<CoderReport>,
    results: Vec<CoderRoundResult>,
) {
    for result in results {
        orchestrator.coder_finished(CoderOutcome {
            task_number: result.task_number,
            ok: result.ok,
            session_id: Some(result.session_id.clone()),
        });
        if let Some(report) = reports
            .iter_mut()
            .find(|report| report.task_number == result.task_number)
        {
            report.session_id = result.session_id;
            report.ok = result.ok;
            report.scenario = result.scenario;
        } else {
            reports.push(CoderReport {
                task_number: result.task_number,
                session_id: result.session_id,
                ok: result.ok,
                scenario: result.scenario,
            });
        }
    }
    reports.sort_by_key(|report| report.task_number);
}

/// Runs plan -> coders -> review orchestration end to end for fake-pi tests.
///
/// Parses the planner reply with [`hive_core::orchestrator::parse_plan`] (falling back to
/// [`hive_core::orchestrator::parse_plan_fallback`]), runs coders with at most
/// `max_parallel_coders` concurrent processes, records failed coders without aborting the run,
/// requests review and routes `REQUEST_CHANGES` fix rounds to the same coder sessions up to
/// `max_fix_rounds`.
pub fn run_orchestration(
    request: &OrchestrationRequest,
) -> Result<OrchestrationReport, OrchestratorError> {
    if request.scenarios.coders.is_empty() {
        return Err(OrchestratorError::Invalid(
            "no coder scenarios configured".to_owned(),
        ));
    }

    let run_id = NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed);
    let max_parallel = request.max_parallel_coders.max(1);
    let mut orchestrator = Orchestrator::new(OrchestratorConfig {
        max_fix_rounds: request.max_fix_rounds,
        max_parallel_coders: max_parallel,
    });
    orchestrator.start_planning();

    // Planner.
    let planner_session = format!("orch-{run_id}-planner");
    let planner_reply = run_prompt(
        &request.pi_bin,
        &request.project_dir,
        &planner_session,
        &request.scenarios.planner,
        &request.plan_prompt,
    )
    .map_err(|err| {
        OrchestratorError::Invalid(format!("planner session {planner_session} failed: {err}"))
    })?;

    let plan = match parse_plan(&planner_reply.text) {
        Ok(plan) => plan,
        // Planner output without numbered tasks: fall back to headings/bullets.
        Err(OrchestratorError::NoTasks) => {
            let fallback = parse_plan_fallback(&planner_reply.text);
            if fallback.tasks.is_empty() {
                return Err(OrchestratorError::NoTasks);
            }
            fallback
        }
        Err(err) => return Err(err),
    };
    orchestrator.set_plan(plan.clone());

    // Map plan tasks to coder scenarios by plan position (task 1 -> coders[0], ...), reusing the
    // last available scenario when there are fewer scenarios than tasks.
    let last_coder_index = request.scenarios.coders.len().saturating_sub(1);
    let mut tasks: Vec<TaskSpec> = Vec::with_capacity(plan.tasks.len());
    for (position, task) in plan.tasks.iter().enumerate() {
        let scenario = request
            .scenarios
            .coders
            .get(position.min(last_coder_index))
            .cloned()
            .ok_or_else(|| {
                OrchestratorError::Invalid("no coder scenarios configured".to_owned())
            })?;
        tasks.push(TaskSpec {
            task_number: task.number,
            title: task.title.clone(),
            session_id: format!("orch-{run_id}-coder-{position}-{}", task.number),
            scenario,
        });
    }

    // Initial coding round.
    let initial_jobs: Vec<CoderJob> = tasks
        .iter()
        .zip(&plan.tasks)
        .map(|(task, plan_task)| CoderJob {
            task_number: task.task_number,
            session_id: task.session_id.clone(),
            scenario: task.scenario.clone(),
            prompt: initial_coder_prompt(plan_task),
        })
        .collect();
    let (initial_results, initial_peak) = run_coder_round(request, initial_jobs, max_parallel);
    let mut coder_reports: Vec<CoderReport> = Vec::new();
    record_coder_round(&mut orchestrator, &mut coder_reports, initial_results);
    let mut max_concurrent_coders = initial_peak;

    let mut fix_rounds: u32 = 0;

    let reviewer_verdict: Option<Verdict> = loop {
        let round = match orchestrator.phase().clone() {
            OrchestratorPhase::Reviewing { round } => round,
            other => {
                return Err(OrchestratorError::Invalid(format!(
                    "review requested in phase {other:?}"
                )));
            }
        };

        // Reviewer: a fresh pi process for every review round.
        let reviewer_session = format!("orch-{run_id}-reviewer-{round}");
        let review_prompt = reviewer_prompt(&tasks, &coder_reports);
        let reviewer_reply = run_prompt(
            &request.pi_bin,
            &request.project_dir,
            &reviewer_session,
            &request.scenarios.reviewer,
            &review_prompt,
        )
        .map_err(|err| {
            OrchestratorError::Invalid(format!("reviewer session {reviewer_session} failed: {err}"))
        })?;

        let verdict = match extract_verdict(&reviewer_reply.text) {
            Some(PiVerdict::Approve) => Verdict::Approve,
            Some(PiVerdict::RequestChanges) => Verdict::RequestChanges,
            // No recognizable `VERDICT:` line: treat the review itself as failed. The state
            // machine has no explicit "fail" transition, so the run ends with
            // `OrchestratorError::Invalid` (no report is produced) instead of guessing a verdict.
            None => {
                return Err(OrchestratorError::Invalid(
                    "reviewer produced no verdict".to_owned(),
                ));
            }
        };
        match orchestrator.on_review(verdict) {
            Ok(()) => match verdict {
                Verdict::Approve => break Some(verdict),
                Verdict::RequestChanges => {
                    fix_rounds += 1;
                    let assignments = orchestrator.fix_assignments().to_vec();
                    let mut fix_jobs: Vec<CoderJob> = Vec::with_capacity(assignments.len());
                    for assignment in &assignments {
                        let task = plan
                            .tasks
                            .iter()
                            .find(|task| task.number == assignment.task_number)
                            .ok_or_else(|| {
                                OrchestratorError::Invalid(format!(
                                    "fix assignment for unknown task {}",
                                    assignment.task_number
                                ))
                            })?;
                        let spec = tasks
                            .iter()
                            .find(|spec| spec.task_number == assignment.task_number)
                            .ok_or_else(|| {
                                OrchestratorError::Invalid(format!(
                                    "fix assignment for unknown task {}",
                                    assignment.task_number
                                ))
                            })?;
                        fix_jobs.push(CoderJob {
                            task_number: assignment.task_number,
                            // Reuse the same coder session id for fix rounds.
                            session_id: assignment.session_id.clone(),
                            scenario: spec.scenario.clone(),
                            prompt: fix_coder_prompt(task, round + 1, &reviewer_reply.text),
                        });
                    }
                    let (fix_results, fix_peak) = run_coder_round(request, fix_jobs, max_parallel);
                    record_coder_round(&mut orchestrator, &mut coder_reports, fix_results);
                    max_concurrent_coders = max_concurrent_coders.max(fix_peak);
                }
            },
            // The state machine already moved to Failed("max fix rounds exceeded"); stop looping
            // and report that terminal phase instead of propagating the error.
            Err(OrchestratorError::MaxFixRoundsExceeded) => break Some(verdict),
            Err(err) => return Err(err),
        }
    };

    Ok(OrchestrationReport {
        final_phase: orchestrator.phase().clone(),
        coder_reports,
        max_concurrent_coders,
        reviewer_verdict,
        fix_rounds,
        fix_assignments: orchestrator.fix_assignments().to_vec(),
    })
}
