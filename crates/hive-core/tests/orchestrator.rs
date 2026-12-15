use hive_core::orchestrator::{
    parse_plan, parse_plan_fallback, CoderOutcome, FixAssignment, Orchestrator, OrchestratorConfig,
    OrchestratorError, OrchestratorPhase, Plan, PlanTask, Verdict,
};

fn three_task_plan() -> Plan {
    Plan {
        tasks: vec![
            PlanTask {
                number: 1,
                title: "Fix parser".to_owned(),
                body: None,
            },
            PlanTask {
                number: 2,
                title: "Add tests".to_owned(),
                body: None,
            },
            PlanTask {
                number: 3,
                title: "Update docs".to_owned(),
                body: None,
            },
        ],
        raw: "1. Fix parser\n2. Add tests\n3. Update docs".to_owned(),
    }
}

fn finish_round(orchestrator: &mut Orchestrator, session_ids: &[&str]) {
    for (index, session_id) in session_ids.iter().enumerate() {
        orchestrator.coder_finished(CoderOutcome {
            task_number: (index + 1) as u32,
            ok: true,
            session_id: Some((*session_id).to_owned()),
        });
    }
}

/// Spec §3 UC-6 / T19: numbered task lines with optional indented bodies are the primary plan
/// contract.
#[test]
#[ignore = "blocked by T19"]
fn parse_numbered_plan_with_three_tasks_and_bodies() {
    let text = "Plan:\n\
        1. Fix parser\n\
        \x20  Handle edge cases in the parser\n\
        \x20  Keep behavior stable\n\
        \n\
        2) Add tests\n\
        \x20  Cover happy path and failures\n\
        \n\
        3. Update docs\n";
    let plan = parse_plan(text).expect("numbered plan");
    assert_eq!(plan.raw, text);
    assert_eq!(
        plan.tasks,
        vec![
            PlanTask {
                number: 1,
                title: "Fix parser".to_owned(),
                body: Some("Handle edge cases in the parser\nKeep behavior stable".to_owned()),
            },
            PlanTask {
                number: 2,
                title: "Add tests".to_owned(),
                body: Some("Cover happy path and failures".to_owned()),
            },
            PlanTask {
                number: 3,
                title: "Update docs".to_owned(),
                body: None,
            },
        ]
    );
}

/// Spec §3 UC-6 / T19: text without a numbered list is rejected by the primary parser.
#[test]
#[ignore = "blocked by T19"]
fn parse_plan_rejects_text_without_numbered_tasks() {
    assert_eq!(
        parse_plan("## Plan\n- fix parser\n- add tests\n"),
        Err(OrchestratorError::NoTasks)
    );
    assert_eq!(parse_plan(""), Err(OrchestratorError::NoTasks));
}

/// Spec T19: fallback parsing accepts markdown headings and bullet lists and never panics.
#[test]
#[ignore = "blocked by T19"]
fn parse_plan_fallback_parses_bullets_and_headings() {
    let bullets = parse_plan_fallback("- Fix parser\n* Add tests\n");
    assert_eq!(
        bullets.tasks,
        vec![
            PlanTask {
                number: 1,
                title: "Fix parser".to_owned(),
                body: None,
            },
            PlanTask {
                number: 2,
                title: "Add tests".to_owned(),
                body: None,
            },
        ]
    );

    let headings = parse_plan_fallback("## Fix parser\nsome notes\n## Add tests\n");
    assert_eq!(
        headings.tasks,
        vec![
            PlanTask {
                number: 1,
                title: "Fix parser".to_owned(),
                body: None,
            },
            PlanTask {
                number: 2,
                title: "Add tests".to_owned(),
                body: None,
            },
        ]
    );

    let empty = parse_plan_fallback("just prose without a list");
    assert!(empty.tasks.is_empty());
    assert_eq!(empty.raw, "just prose without a list");

    // Numbered plans stay primary even in fallback mode.
    let numbered = parse_plan_fallback("1. Fix parser\n2. Add tests\n");
    assert_eq!(numbered.tasks.len(), 2);
}

/// Spec §8.3 / T19: default pipeline limits.
#[test]
#[ignore = "blocked by T19"]
fn default_config_matches_spec() {
    assert_eq!(
        OrchestratorConfig::default(),
        OrchestratorConfig {
            max_fix_rounds: 2,
            max_parallel_coders: 3,
        }
    );
}

/// Spec §3 UC-6 mode B / T19: plan -> 3 coders -> review -> approve -> done.
#[test]
#[ignore = "blocked by T19"]
fn happy_path_three_tasks_reaches_done() {
    let mut orchestrator = Orchestrator::new(OrchestratorConfig::default());
    orchestrator.start_planning();
    assert_eq!(orchestrator.phase(), &OrchestratorPhase::Planning);

    orchestrator.set_plan(three_task_plan());
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Coding { round: 0 }
    );

    orchestrator.coder_finished(CoderOutcome {
        task_number: 1,
        ok: true,
        session_id: Some("coder-1".to_owned()),
    });
    orchestrator.coder_finished(CoderOutcome {
        task_number: 2,
        ok: true,
        session_id: Some("coder-2".to_owned()),
    });
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Coding { round: 0 }
    );
    orchestrator.coder_finished(CoderOutcome {
        task_number: 3,
        ok: true,
        session_id: Some("coder-3".to_owned()),
    });
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Reviewing { round: 0 }
    );

    orchestrator
        .on_review(Verdict::Approve)
        .expect("approve verdict");
    assert_eq!(orchestrator.phase(), &OrchestratorPhase::Done);
}

/// Spec §3 UC-6 / T19: a failed coder does not abort the run; all tasks still reach review.
#[test]
#[ignore = "blocked by T19"]
fn failed_coder_is_recorded_without_aborting() {
    let mut orchestrator = Orchestrator::new(OrchestratorConfig::default());
    orchestrator.start_planning();
    orchestrator.set_plan(three_task_plan());

    orchestrator.coder_finished(CoderOutcome {
        task_number: 1,
        ok: true,
        session_id: Some("coder-1".to_owned()),
    });
    orchestrator.coder_finished(CoderOutcome {
        task_number: 2,
        ok: false,
        session_id: Some("coder-2".to_owned()),
    });
    orchestrator.coder_finished(CoderOutcome {
        task_number: 3,
        ok: true,
        session_id: Some("coder-3".to_owned()),
    });

    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Reviewing { round: 0 }
    );
    orchestrator
        .on_review(Verdict::Approve)
        .expect("approve verdict");
    assert_eq!(orchestrator.phase(), &OrchestratorPhase::Done);
}

/// Spec §3 UC-6 / T19: two `REQUEST_CHANGES` rounds route fixes to the same coder sessions.
#[test]
#[ignore = "blocked by T19"]
fn two_request_changes_rounds_reuse_coder_sessions() {
    let mut orchestrator = Orchestrator::new(OrchestratorConfig::default());
    orchestrator.start_planning();
    orchestrator.set_plan(three_task_plan());
    finish_round(&mut orchestrator, &["coder-1", "coder-2", "coder-3"]);

    orchestrator
        .on_review(Verdict::RequestChanges)
        .expect("first request changes");
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Coding { round: 1 }
    );
    assert_eq!(
        orchestrator.fix_assignments(),
        &[
            FixAssignment {
                task_number: 1,
                session_id: "coder-1".to_owned(),
            },
            FixAssignment {
                task_number: 2,
                session_id: "coder-2".to_owned(),
            },
            FixAssignment {
                task_number: 3,
                session_id: "coder-3".to_owned(),
            },
        ]
    );

    finish_round(&mut orchestrator, &["coder-1", "coder-2", "coder-3"]);
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Reviewing { round: 1 }
    );
    orchestrator
        .on_review(Verdict::RequestChanges)
        .expect("second request changes");
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Coding { round: 2 }
    );
    assert_eq!(
        orchestrator.fix_assignments(),
        &[
            FixAssignment {
                task_number: 1,
                session_id: "coder-1".to_owned(),
            },
            FixAssignment {
                task_number: 2,
                session_id: "coder-2".to_owned(),
            },
            FixAssignment {
                task_number: 3,
                session_id: "coder-3".to_owned(),
            },
        ]
    );
}

/// Spec §3 UC-6 / T19: exceeding `max_fix_rounds` fails the run.
#[test]
#[ignore = "blocked by T19"]
fn third_request_changes_fails_with_max_fix_rounds_exceeded() {
    let mut orchestrator = Orchestrator::new(OrchestratorConfig::default());
    orchestrator.start_planning();
    orchestrator.set_plan(three_task_plan());

    finish_round(&mut orchestrator, &["coder-1", "coder-2", "coder-3"]);
    orchestrator
        .on_review(Verdict::RequestChanges)
        .expect("round 0 to 1");
    finish_round(&mut orchestrator, &["coder-1", "coder-2", "coder-3"]);
    orchestrator
        .on_review(Verdict::RequestChanges)
        .expect("round 1 to 2");
    finish_round(&mut orchestrator, &["coder-1", "coder-2", "coder-3"]);

    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Reviewing { round: 2 }
    );
    assert_eq!(
        orchestrator.on_review(Verdict::RequestChanges),
        Err(OrchestratorError::MaxFixRoundsExceeded)
    );
    assert_eq!(
        orchestrator.phase(),
        &OrchestratorPhase::Failed("max fix rounds exceeded".to_owned())
    );
}
