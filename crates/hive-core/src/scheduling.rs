//! Session concurrency limit and role/subscription routing (spec §3 UC-3, §7 `queued`, §10,
//! §13; plan T20).
//!
//! The code in this module is a red specification skeleton: types and signatures are final,
//! behavior is filled in by T20.

use crate::domain::SessionId;

/// Role of a session in a pipeline or a standalone run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Planner,
    Coder,
    Reviewer,
}

/// Which provider subscription a session runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubscriptionChoice {
    Active,
    Fallback,
}

/// A request to start a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequest {
    pub id: SessionId,
    pub role: Role,
    /// Manual per-session subscription override; wins over role routing when available.
    pub override_choice: Option<SubscriptionChoice>,
}

/// Scheduling configuration, see spec §8.3 `[general] max_concurrent_sessions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulingConfig {
    /// Maximum number of sessions that may hold a concurrency slot at the same time.
    pub max_concurrent: u32,
}

impl Default for SchedulingConfig {
    fn default() -> Self {
        Self { max_concurrent: 3 }
    }
}

/// A session that may start immediately on the chosen subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartDecision {
    pub id: SessionId,
    pub choice: SubscriptionChoice,
}

/// Result of submitting a session request to the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The session gets a slot and may spawn its process now.
    Start(StartDecision),
    /// The session waits in FIFO order until a slot and a subscription are available.
    Queue,
}

/// Enforces the concurrency limit and routes sessions to the active/fallback subscription.
#[allow(dead_code)]
pub struct Scheduler {
    config: SchedulingConfig,
    // T20 adds active session bookkeeping and the FIFO request queue.
}

impl Scheduler {
    /// Creates a scheduler with the given concurrency limit.
    pub fn new(_config: SchedulingConfig) -> Self {
        todo!("T20: create the scheduler")
    }

    /// Submits a session request and decides whether it starts or queues.
    ///
    /// Rules, in order:
    /// 1. If `active_count >= max_concurrent`, returns `Decision::Queue` regardless of
    ///    subscription availability; the request is appended to the FIFO queue.
    /// 2. Otherwise chooses a subscription via [`assign_choice`], using the number of currently
    ///    active Coder sessions assigned to the Active subscription as `active_coders`. If no
    ///    subscription is available, returns `Decision::Queue`.
    /// 3. Otherwise reserves a slot and returns `Decision::Start` with the chosen subscription.
    ///
    /// The availability flags are remembered with the queued request so [`Scheduler::on_finished`]
    /// can evaluate it later against the same rule.
    pub fn submit(
        &mut self,
        _request: SessionRequest,
        _active_available: bool,
        _fallback_available: bool,
    ) -> Decision {
        todo!("T20: enforce the concurrency limit and route the session to a subscription")
    }

    /// Frees the concurrency slot held by `id` and starts the next queued request.
    ///
    /// The next request is taken from the front of the FIFO queue (never skipping requests) and
    /// started only when a subscription can be assigned to it. Returns `None` when `id` was not
    /// active, the queue is empty, or the queue head has no available subscription; in the last
    /// case the request stays queued.
    pub fn on_finished(&mut self, _id: &SessionId) -> Option<StartDecision> {
        todo!("T20: release the slot and start the next queued request in FIFO order")
    }

    /// Number of sessions currently holding a concurrency slot.
    pub fn active_count(&self) -> u32 {
        todo!("T20: return the active session count")
    }

    /// Number of requests waiting in the queue.
    pub fn queued_len(&self) -> usize {
        todo!("T20: return the queued request count")
    }

    /// Whether `id` is currently waiting in the queue.
    pub fn is_queued(&self, _id: &SessionId) -> bool {
        todo!("T20: report whether a session is queued")
    }
}

/// Chooses the subscription for a session request.
///
/// Rules, in order:
/// 1. A manual `override_choice` always wins: it is returned when that subscription is
///    available, and `None` is returned when it is unavailable (an override never falls back to
///    the other subscription).
/// 2. Without an override, `Planner` and `Reviewer` prefer `Active`. `Coder` prefers `Active`
///    while `active_coders < max(1, max_concurrent / 2)` and `Fallback` otherwise, where
///    `active_coders` is the number of currently active Coder sessions assigned to `Active`.
/// 3. If the preferred subscription is unavailable, the other subscription is used when it is
///    available.
/// 4. If neither subscription is available, returns `None`.
pub fn assign_choice(
    _role: Role,
    _active_available: bool,
    _fallback_available: bool,
    _override_choice: Option<SubscriptionChoice>,
    _active_coders: u32,
    _max_concurrent: u32,
) -> Option<SubscriptionChoice> {
    todo!("T20: assign active/fallback subscription according to role and override")
}
