use hive_core::scheduling::{
    assign_choice, Decision, Role, Scheduler, SchedulingConfig, SessionRequest, StartDecision,
    SubscriptionChoice,
};
use hive_core::SessionId;

fn request(id: &str, role: Role) -> SessionRequest {
    SessionRequest {
        id: SessionId::new(id),
        role,
        override_choice: None,
    }
}

fn override_request(id: &str, role: Role, choice: SubscriptionChoice) -> SessionRequest {
    SessionRequest {
        id: SessionId::new(id),
        role,
        override_choice: Some(choice),
    }
}

/// Spec §3 UC-3 / plan T20: six submissions with limit 3 start three and queue three.
#[test]
fn six_submissions_with_limit_three_start_three_and_queue_three() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let mut started = Vec::new();
    let mut queued = Vec::new();
    for index in 0..6 {
        let id = SessionId::new(format!("s{index}"));
        match scheduler.submit(request(id.as_str(), Role::Coder), true, true) {
            Decision::Start(decision) => started.push(decision.id),
            Decision::Queue => queued.push(id),
        }
    }

    assert_eq!(
        started,
        vec![
            SessionId::new("s0"),
            SessionId::new("s1"),
            SessionId::new("s2"),
        ]
    );
    assert_eq!(
        queued,
        vec![
            SessionId::new("s3"),
            SessionId::new("s4"),
            SessionId::new("s5"),
        ]
    );
    assert_eq!(scheduler.active_count(), 3);
    assert_eq!(scheduler.queued_len(), 3);
    assert!(!scheduler.is_queued(&SessionId::new("s0")));
    assert!(scheduler.is_queued(&SessionId::new("s3")));
    assert!(scheduler.is_queued(&SessionId::new("s4")));
    assert!(scheduler.is_queued(&SessionId::new("s5")));
}

/// Plan T20: finishing one session frees its slot and starts the next queued request in FIFO
/// order, never exceeding the concurrency limit.
#[test]
fn on_finished_starts_next_queued_request_in_fifo_order() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    for index in 0..6 {
        let id = format!("s{index}");
        scheduler.submit(request(&id, Role::Coder), true, true);
    }

    let next = scheduler
        .on_finished(&SessionId::new("s1"))
        .expect("a queued request must start after a slot is freed");
    assert_eq!(next.id, SessionId::new("s3"));
    assert_eq!(scheduler.active_count(), 3);
    assert_eq!(scheduler.queued_len(), 2);
    assert!(!scheduler.is_queued(&SessionId::new("s3")));
    assert!(scheduler.is_queued(&SessionId::new("s4")));
    assert!(scheduler.active_count() <= 3);

    let next = scheduler
        .on_finished(&SessionId::new("s0"))
        .expect("the next queued request must start in FIFO order");
    assert_eq!(next.id, SessionId::new("s4"));
    assert_eq!(scheduler.active_count(), 3);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_queued(&SessionId::new("s5")));
    assert!(scheduler.active_count() <= 3);
}

/// Plan T20: a manual override is respected even when the role prefers Active; an override whose
/// subscription is unavailable is queued rather than silently moved to the other subscription.
#[test]
fn override_is_respected_and_unavailable_override_is_queued() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let id = SessionId::new("override-fallback");
    let decision = scheduler.submit(
        override_request(
            "override-fallback",
            Role::Planner,
            SubscriptionChoice::Fallback,
        ),
        true,
        true,
    );
    assert_eq!(
        decision,
        Decision::Start(StartDecision {
            id: id.clone(),
            choice: SubscriptionChoice::Fallback,
        })
    );

    let unavailable = SessionId::new("override-active-unavailable");
    let decision = scheduler.submit(
        override_request(
            "override-active-unavailable",
            Role::Coder,
            SubscriptionChoice::Active,
        ),
        false,
        true,
    );
    assert_eq!(decision, Decision::Queue);
    assert!(scheduler.is_queued(&unavailable));
    assert_eq!(scheduler.queued_len(), 1);

    assert_eq!(
        assign_choice(
            Role::Coder,
            true,
            true,
            Some(SubscriptionChoice::Fallback),
            0,
            3
        ),
        Some(SubscriptionChoice::Fallback)
    );
    assert_eq!(
        assign_choice(
            Role::Coder,
            false,
            true,
            Some(SubscriptionChoice::Active),
            0,
            3
        ),
        None
    );
    assert_eq!(
        assign_choice(
            Role::Coder,
            true,
            false,
            Some(SubscriptionChoice::Fallback),
            0,
            3
        ),
        None
    );
}

/// Spec §10 / plan T20: Planner and Reviewer prefer the active subscription, falling back only
/// when Active is unavailable.
#[test]
fn planner_and_reviewer_prefer_active() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let planner = SessionId::new("planner");
    let reviewer = SessionId::new("reviewer");
    assert_eq!(
        scheduler.submit(request("planner", Role::Planner), true, true),
        Decision::Start(StartDecision {
            id: planner,
            choice: SubscriptionChoice::Active,
        })
    );
    assert_eq!(
        scheduler.submit(request("reviewer", Role::Reviewer), true, true),
        Decision::Start(StartDecision {
            id: reviewer,
            choice: SubscriptionChoice::Active,
        })
    );

    assert_eq!(
        assign_choice(Role::Planner, true, true, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Reviewer, true, true, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Planner, false, true, None, 0, 3),
        Some(SubscriptionChoice::Fallback)
    );
    assert_eq!(
        assign_choice(Role::Reviewer, false, true, None, 0, 3),
        Some(SubscriptionChoice::Fallback)
    );
}

/// Spec §10 / plan T20: with max_concurrent = 3 coders get Active while fewer than
/// max(1, max_concurrent / 2) = 1 active coders are on Active, otherwise Fallback. The concrete
/// sequence for six coders is Active, Fallback, Fallback, then three queued.
#[test]
fn coders_distribute_active_and_fallback_per_documented_rule() {
    assert_eq!(
        assign_choice(Role::Coder, true, true, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Coder, true, true, None, 1, 3),
        Some(SubscriptionChoice::Fallback)
    );
    assert_eq!(
        assign_choice(Role::Coder, true, true, None, 2, 3),
        Some(SubscriptionChoice::Fallback)
    );
    // max(1, 4 / 2) = 2 active coders are allowed on Active when the limit is 4.
    assert_eq!(
        assign_choice(Role::Coder, true, true, None, 1, 4),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Coder, true, true, None, 2, 4),
        Some(SubscriptionChoice::Fallback)
    );

    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let decisions: Vec<Decision> = (0..6)
        .map(|index| scheduler.submit(request(&format!("c{index}"), Role::Coder), true, true))
        .collect();
    assert_eq!(
        decisions,
        vec![
            Decision::Start(StartDecision {
                id: SessionId::new("c0"),
                choice: SubscriptionChoice::Active,
            }),
            Decision::Start(StartDecision {
                id: SessionId::new("c1"),
                choice: SubscriptionChoice::Fallback,
            }),
            Decision::Start(StartDecision {
                id: SessionId::new("c2"),
                choice: SubscriptionChoice::Fallback,
            }),
            Decision::Queue,
            Decision::Queue,
            Decision::Queue,
        ]
    );
}

/// Spec §10 / plan T20: when the fallback subscription is unavailable, sessions that prefer
/// Fallback (loaded coders) stay on Active.
#[test]
fn fallback_unavailable_keeps_active() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    assert_eq!(
        scheduler.submit(request("planner", Role::Planner), true, false),
        Decision::Start(StartDecision {
            id: SessionId::new("planner"),
            choice: SubscriptionChoice::Active,
        })
    );
    assert_eq!(
        scheduler.submit(request("coder", Role::Coder), true, false),
        Decision::Start(StartDecision {
            id: SessionId::new("coder"),
            choice: SubscriptionChoice::Active,
        })
    );

    assert_eq!(
        assign_choice(Role::Planner, true, false, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Reviewer, true, false, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Coder, true, false, None, 0, 3),
        Some(SubscriptionChoice::Active)
    );
    assert_eq!(
        assign_choice(Role::Coder, true, false, None, 1, 3),
        Some(SubscriptionChoice::Active)
    );
}

/// Spec §10 / plan T20: no subscription available queues the request; no slot is consumed.
#[test]
fn no_subscription_available_queues_request() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let id = SessionId::new("no-subs");
    assert_eq!(
        scheduler.submit(request("no-subs", Role::Planner), false, false),
        Decision::Queue
    );
    assert_eq!(scheduler.active_count(), 0);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_queued(&id));
    assert_eq!(assign_choice(Role::Coder, false, false, None, 0, 3), None);
    assert_eq!(assign_choice(Role::Planner, false, false, None, 0, 3), None);
}

/// Plan T20: finishing a session with an empty queue frees the slot and returns None.
#[test]
fn on_finished_with_empty_queue_returns_none() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let id = SessionId::new("solo");
    assert_eq!(
        scheduler.submit(request("solo", Role::Planner), true, true),
        Decision::Start(StartDecision {
            id: id.clone(),
            choice: SubscriptionChoice::Active,
        })
    );

    assert_eq!(scheduler.on_finished(&id), None);
    assert_eq!(scheduler.active_count(), 0);
    assert_eq!(scheduler.queued_len(), 0);
}

/// M5/T20 review finding: `is_active` reports only sessions that currently hold a slot.
#[test]
fn is_active_tracks_slot_holders_only() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 2 });
    let a = SessionId::new("a");
    let b = SessionId::new("b");
    let c = SessionId::new("c");

    assert_eq!(
        scheduler.submit(request("a", Role::Coder), true, true),
        Decision::Start(StartDecision {
            id: a.clone(),
            choice: SubscriptionChoice::Active,
        })
    );
    assert_eq!(
        scheduler.submit(request("b", Role::Coder), true, true),
        Decision::Start(StartDecision {
            id: b.clone(),
            choice: SubscriptionChoice::Fallback,
        })
    );
    assert_eq!(
        scheduler.submit(request("c", Role::Coder), true, true),
        Decision::Queue
    );
    assert!(scheduler.is_active(&a));
    assert!(scheduler.is_active(&b));
    assert!(!scheduler.is_active(&c));

    let next = scheduler
        .on_finished(&a)
        .expect("finishing an active session starts the queued one");
    assert_eq!(next.id, c);
    assert!(!scheduler.is_active(&a));
    assert!(scheduler.is_active(&b));
    assert!(scheduler.is_active(&SessionId::new("c")));
}

/// Raising the concurrency limit lets queued requests start without any session finishing, in
/// FIFO order and within the new limit.
#[test]
fn set_max_concurrent_raising_limit_then_try_start_queued_starts_fifo_head() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 1 });
    let b = SessionId::new("b");
    let c = SessionId::new("c");

    assert!(matches!(
        scheduler.submit(request("a", Role::Coder), true, true),
        Decision::Start(_)
    ));
    assert_eq!(
        scheduler.submit(request("b", Role::Coder), true, true),
        Decision::Queue
    );
    assert_eq!(
        scheduler.submit(request("c", Role::Coder), true, true),
        Decision::Queue
    );
    assert_eq!(scheduler.active_count(), 1);
    assert_eq!(scheduler.queued_len(), 2);
    assert_eq!(scheduler.try_start_queued(), None);

    scheduler.set_max_concurrent(2);
    assert_eq!(scheduler.max_concurrent(), 2);
    let expected = StartDecision {
        id: b,
        choice: assign_choice(Role::Coder, true, true, None, 1, 2)
            .expect("a Coder with both subscriptions available must get a choice"),
    };
    assert_eq!(scheduler.try_start_queued(), Some(expected));
    assert_eq!(scheduler.active_count(), 2);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_active(&SessionId::new("a")));
    assert!(scheduler.is_active(&SessionId::new("b")));
    assert!(scheduler.is_queued(&SessionId::new("c")));
    assert_eq!(scheduler.try_start_queued(), None);

    scheduler.set_max_concurrent(3);
    let next = scheduler
        .try_start_queued()
        .expect("raising the limit to 3 must start the last queued request");
    assert_eq!(next.id, c);
    assert_eq!(scheduler.active_count(), 3);
    assert_eq!(scheduler.queued_len(), 0);
    assert_eq!(scheduler.try_start_queued(), None);
}

/// Lowering the limit below the number of active sessions keeps the active slots untouched,
/// queues new requests, and waits until active sessions fall below the new limit.
#[test]
fn set_max_concurrent_lowering_keeps_active_and_queues_new_requests() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    let a = SessionId::new("a");
    let b = SessionId::new("b");
    let c = SessionId::new("c");
    let d = SessionId::new("d");
    assert!(matches!(
        scheduler.submit(request("a", Role::Coder), true, true),
        Decision::Start(_)
    ));
    assert!(matches!(
        scheduler.submit(request("b", Role::Coder), true, true),
        Decision::Start(_)
    ));
    assert!(matches!(
        scheduler.submit(request("c", Role::Coder), true, true),
        Decision::Start(_)
    ));

    scheduler.set_max_concurrent(1);
    assert_eq!(scheduler.max_concurrent(), 1);
    assert_eq!(scheduler.active_count(), 3);
    assert_eq!(
        scheduler.submit(request("d", Role::Coder), true, true),
        Decision::Queue
    );
    assert!(scheduler.is_queued(&d));

    // Two active sessions are still at or above the limit of 1, so `d` stays queued.
    assert_eq!(scheduler.on_finished(&a), None);
    assert_eq!(scheduler.active_count(), 2);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_queued(&d));

    assert_eq!(scheduler.on_finished(&b), None);
    assert_eq!(scheduler.active_count(), 1);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_queued(&d));

    let next = scheduler
        .on_finished(&c)
        .expect("the last finish frees capacity under the new limit");
    assert_eq!(next.id, d);
    assert_eq!(scheduler.active_count(), 1);
    assert_eq!(scheduler.queued_len(), 0);
}

/// A limit below 1 is clamped to 1 so the scheduler never reports a zero limit.
#[test]
fn set_max_concurrent_clamps_zero_and_reports_value() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    assert_eq!(scheduler.max_concurrent(), 3);

    scheduler.set_max_concurrent(0);
    assert_eq!(scheduler.max_concurrent(), 1);

    scheduler.set_max_concurrent(5);
    assert_eq!(scheduler.max_concurrent(), 5);
}

/// `try_start_queued` is a no-op with an empty queue and leaves a head queued when no
/// subscription is available for it.
#[test]
fn try_start_queued_returns_none_with_empty_queue_or_unavailable_subscription() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 3 });
    assert_eq!(scheduler.try_start_queued(), None);
    assert_eq!(scheduler.active_count(), 0);
    assert_eq!(scheduler.queued_len(), 0);

    let blocked = SessionId::new("blocked");
    assert_eq!(
        scheduler.submit(request("blocked", Role::Planner), false, false),
        Decision::Queue
    );
    assert_eq!(scheduler.queued_len(), 1);
    assert_eq!(scheduler.try_start_queued(), None);
    assert_eq!(scheduler.active_count(), 0);
    assert_eq!(scheduler.queued_len(), 1);
    assert!(scheduler.is_queued(&blocked));
}

/// A limit below 1 passed to the constructor is clamped to 1, so one request can start.
#[test]
fn new_clamps_zero_limit_to_one() {
    let mut scheduler = Scheduler::new(SchedulingConfig { max_concurrent: 0 });
    assert_eq!(scheduler.max_concurrent(), 1);
    assert!(matches!(
        scheduler.submit(request("a", Role::Coder), true, true),
        Decision::Start(_)
    ));
    assert_eq!(scheduler.active_count(), 1);
    assert_eq!(
        scheduler.submit(request("b", Role::Coder), true, true),
        Decision::Queue
    );
    assert_eq!(scheduler.queued_len(), 1);
}
