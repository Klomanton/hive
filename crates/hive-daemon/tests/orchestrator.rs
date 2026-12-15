use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use hive_core::orchestrator::OrchestratorPhase;
use hive_daemon::orchestrator_task::{run_orchestration, OrchestrationRequest, RoleScenarios};
use hive_testkit::{binary_path, pi_fixture, read_lines, scenario_path};
use serde_json::{json, Value};

/// Builds a fake-pi scenario in a temp directory from the `plan_three_tasks.jsonl` event fixture.
fn plan_scenario(dir: &Path) -> PathBuf {
    let lines = read_lines(pi_fixture("plan_three_tasks")).expect("read plan fixture");
    let steps: Vec<Value> = lines
        .iter()
        .map(|line| {
            let event: Value = serde_json::from_str(line).expect("parse plan fixture event");
            json!({"kind": "event", "event": event})
        })
        .collect();
    let scenario = json!({
        "name": "plan_three_tasks",
        "state": {"sessionName": "planner"},
        "prompt": steps,
    });
    let path = dir.join("plan_three_tasks.json");
    fs::write(
        &path,
        serde_json::to_string(&scenario).expect("serialize plan scenario"),
    )
    .expect("write plan scenario");
    path
}

/// Wraps fake-pi so the first reviewer run uses `review_request_changes` and the next uses
/// `review_approve`. The wrapper swaps only the `--scenario` argument; all other roles pass
/// through unchanged.
fn review_sequence_pi_bin(dir: &Path) -> PathBuf {
    let fake = binary_path().expect("fake-pi binary");
    let rc_path = scenario_path("review_request_changes");
    let approve_path = scenario_path("review_approve");
    let counter = dir.join("review-count");
    let script = dir.join("pi-review-sequence");
    let body = r#"#!/usr/bin/env bash
set -euo pipefail
rc="@RC@"
approve="@APPROVE@"
counter="@COUNTER@"
fake="@FAKE@"
args=("$@")
for i in "${!args[@]}"; do
  if [[ "${args[$i]}" == "--scenario" ]]; then
    next=$((i + 1))
    if [[ "${args[$next]}" == "$rc" ]]; then
      count=0
      if [[ -f "$counter" ]]; then count="$(cat "$counter")"; fi
      count=$((count + 1))
      printf '%s' "$count" > "$counter"
      if (( count >= 2 )); then args[$next]="$approve"; fi
    fi
  fi
done
exec "$fake" "${args[@]}"
"#;
    let body = body
        .replace("@RC@", &rc_path.display().to_string())
        .replace("@APPROVE@", &approve_path.display().to_string())
        .replace("@COUNTER@", &counter.display().to_string())
        .replace("@FAKE@", &fake.display().to_string());
    fs::write(&script, body).expect("write pi wrapper");
    let mut permissions = fs::metadata(&script).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).expect("chmod wrapper");
    script
}

fn request(
    project_dir: &Path,
    pi_bin: PathBuf,
    planner: PathBuf,
    coders: Vec<PathBuf>,
    reviewer: PathBuf,
    max_fix_rounds: u32,
) -> OrchestrationRequest {
    OrchestrationRequest {
        project_dir: project_dir.to_path_buf(),
        plan_prompt: "Create a numbered implementation plan".to_owned(),
        pi_bin,
        scenarios: RoleScenarios {
            planner,
            coders,
            reviewer,
        },
        max_parallel_coders: 3,
        max_fix_rounds,
    }
}

/// Spec §3 UC-6 mode B / T19: plan with 3 tasks -> 3 parallel coders -> reviewer approve -> done.
#[test]
#[ignore = "blocked by T19"]
fn happy_path_three_coders_then_approve() {
    let dir = tempfile::tempdir().expect("tempdir");
    let planner = plan_scenario(dir.path());
    let basic = scenario_path("basic_run");
    let req = request(
        dir.path(),
        binary_path().expect("fake-pi binary"),
        planner,
        vec![basic.clone(), basic.clone(), basic.clone()],
        scenario_path("review_approve"),
        2,
    );

    let report = run_orchestration(&req).expect("orchestration");
    assert_eq!(report.final_phase, OrchestratorPhase::Done);
    assert_eq!(report.coder_reports.len(), 3);
    assert!(report.coder_reports.iter().all(|coder| coder.ok));
    assert_eq!(report.max_concurrent_coders, 3);
    assert_eq!(
        report.reviewer_verdict,
        Some(hive_core::orchestrator::Verdict::Approve)
    );
    assert_eq!(report.fix_rounds, 0);
}

/// Spec §3 UC-6 / T19: one crashing coder is reported but does not abort the run.
#[test]
#[ignore = "blocked by T19"]
fn failed_coder_does_not_abort_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let planner = plan_scenario(dir.path());
    let basic = scenario_path("basic_run");
    let req = request(
        dir.path(),
        binary_path().expect("fake-pi binary"),
        planner,
        vec![basic.clone(), scenario_path("crash"), basic],
        scenario_path("review_approve"),
        2,
    );

    let report = run_orchestration(&req).expect("orchestration");
    assert_eq!(report.final_phase, OrchestratorPhase::Done);
    assert_eq!(report.coder_reports.len(), 3);
    let failed: Vec<_> = report
        .coder_reports
        .iter()
        .filter(|coder| !coder.ok)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].task_number, 2);
    assert_eq!(
        report.coder_reports.iter().filter(|coder| coder.ok).count(),
        2
    );
    assert_eq!(
        report.reviewer_verdict,
        Some(hive_core::orchestrator::Verdict::Approve)
    );
}

/// Spec §3 UC-6 / T19: `REQUEST_CHANGES` starts one fix round routed to the same coder session
/// ids, then the second reviewer run approves.
#[test]
#[ignore = "blocked by T19"]
fn request_changes_fix_round_reuses_coder_sessions_then_approves() {
    let dir = tempfile::tempdir().expect("tempdir");
    let planner = plan_scenario(dir.path());
    let basic = scenario_path("basic_run");
    let req = request(
        dir.path(),
        review_sequence_pi_bin(dir.path()),
        planner,
        vec![basic.clone(), basic.clone(), basic],
        scenario_path("review_request_changes"),
        1,
    );

    let report = run_orchestration(&req).expect("orchestration");
    assert_eq!(report.final_phase, OrchestratorPhase::Done);
    assert_eq!(report.fix_rounds, 1);
    assert_eq!(
        report.reviewer_verdict,
        Some(hive_core::orchestrator::Verdict::Approve)
    );
    assert_eq!(report.fix_assignments.len(), 3);
    for assignment in &report.fix_assignments {
        let coder = report
            .coder_reports
            .iter()
            .find(|coder| coder.task_number == assignment.task_number)
            .expect("coder report for fix assignment");
        assert_eq!(assignment.session_id, coder.session_id);
    }
}
