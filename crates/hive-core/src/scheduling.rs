//! Session concurrency limit and role/subscription routing (spec §3 UC-3, §7 `queued`, §10,
//! §13; plan T20).

use std::collections::VecDeque;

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

/// An active session holding a concurrency slot.
#[derive(Debug, Clone)]
struct ActiveSession {
    id: SessionId,
    role: Role,
    choice: SubscriptionChoice,
}

/// A queued request together with the availability flags seen at submit time.
#[derive(Debug, Clone)]
struct QueuedRequest {
    request: SessionRequest,
    active_available: bool,
    fallback_available: bool,
}

/// Enforces the concurrency limit and routes sessions to the active/fallback subscription.
pub struct Scheduler {
    config: SchedulingConfig,
    active: Vec<ActiveSession>,
    queue: VecDeque<QueuedRequest>,
}

impl Scheduler {
    /// Creates a scheduler with the given concurrency limit.
    ///
    /// Values below `1` are clamped to `1`, same as [`Scheduler::set_max_concurrent`].
    pub fn new(mut config: SchedulingConfig) -> Self {
        config.max_concurrent = config.max_concurrent.max(1);
        Self {
            config,
            active: Vec::new(),
            queue: VecDeque::new(),
        }
    }

    /// Number of active Coder sessions assigned to the Active subscription.
    fn active_coders(&self) -> u32 {
        self.active
            .iter()
            .filter(|session| {
                session.role == Role::Coder && session.choice == SubscriptionChoice::Active
            })
            .count() as u32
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
    ///
    /// A duplicate request for an `id` that is already active or already queued is not added a
    /// second time: it returns `Decision::Queue` and leaves the existing bookkeeping intact.
    pub fn submit(
        &mut self,
        request: SessionRequest,
        active_available: bool,
        fallback_available: bool,
    ) -> Decision {
        let duplicate = self.active.iter().any(|session| session.id == request.id)
            || self
                .queue
                .iter()
                .any(|queued| queued.request.id == request.id);
        if duplicate {
            return Decision::Queue;
        }

        if self.active.len() as u32 >= self.config.max_concurrent {
            self.queue.push_back(QueuedRequest {
                request,
                active_available,
                fallback_available,
            });
            return Decision::Queue;
        }

        let choice = assign_choice(
            request.role,
            active_available,
            fallback_available,
            request.override_choice,
            self.active_coders(),
            self.config.max_concurrent,
        );
        match choice {
            Some(choice) => {
                let id = request.id;
                self.active.push(ActiveSession {
                    id: id.clone(),
                    role: request.role,
                    choice,
                });
                Decision::Start(StartDecision { id, choice })
            }
            None => {
                self.queue.push_back(QueuedRequest {
                    request,
                    active_available,
                    fallback_available,
                });
                Decision::Queue
            }
        }
    }

    /// Current concurrency limit, i.e. the maximum number of sessions that may hold a slot.
    pub fn max_concurrent(&self) -> u32 {
        self.config.max_concurrent
    }

    /// Updates the concurrency limit at runtime.
    ///
    /// Values below `1` are clamped to `1`. Active slots and the FIFO queue are left untouched;
    /// use [`Scheduler::try_start_queued`] afterwards to start queued requests when the raised
    /// limit leaves free capacity.
    pub fn set_max_concurrent(&mut self, max_concurrent: u32) {
        self.config.max_concurrent = max_concurrent.max(1);
    }

    /// Tries to start the FIFO queue head without a session finishing.
    ///
    /// Returns `None` when the concurrency limit is already reached, the queue is empty, or
    /// [`assign_choice`] returns `None` for the queue head (evaluated with the availability flags
    /// stored at submit time, the current active Coder count and the current limit); in every
    /// case the head stays queued and is never skipped. Otherwise pops the head, reserves a slot
    /// for it and returns `Some(StartDecision)`.
    pub fn try_start_queued(&mut self) -> Option<StartDecision> {
        if self.active.len() as u32 >= self.config.max_concurrent {
            return None;
        }
        let head = self.queue.front()?;
        let choice = assign_choice(
            head.request.role,
            head.active_available,
            head.fallback_available,
            head.request.override_choice,
            self.active_coders(),
            self.config.max_concurrent,
        )?;

        let queued = self.queue.pop_front()?;
        let id = queued.request.id;
        self.active.push(ActiveSession {
            id: id.clone(),
            role: queued.request.role,
            choice,
        });
        Some(StartDecision { id, choice })
    }

    /// Frees the concurrency slot held by `id` and starts the next queued request.
    ///
    /// Returns `None` when `id` is not active. Otherwise the slot is released and the result of
    /// [`Scheduler::try_start_queued`] is returned: the FIFO head starts only when the limit
    /// allows it and a subscription can be assigned to it, otherwise the head stays queued and
    /// `None` is returned.
    pub fn on_finished(&mut self, id: &SessionId) -> Option<StartDecision> {
        let position = self.active.iter().position(|session| &session.id == id)?;
        self.active.remove(position);

        self.try_start_queued()
    }

    /// Number of sessions currently holding a concurrency slot.
    pub fn active_count(&self) -> u32 {
        self.active.len() as u32
    }

    /// Number of requests waiting in the queue.
    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    /// Whether `id` currently holds a concurrency slot.
    pub fn is_active(&self, id: &SessionId) -> bool {
        self.active.iter().any(|session| &session.id == id)
    }

    /// Whether `id` is currently waiting in the queue.
    pub fn is_queued(&self, id: &SessionId) -> bool {
        self.queue.iter().any(|queued| &queued.request.id == id)
    }

    /// Removes a queued request for `id` without touching active slots.
    ///
    /// Returns `true` when the request was queued and removed; an active or unknown `id` is a
    /// no-op returning `false`.
    pub fn cancel(&mut self, id: &SessionId) -> bool {
        let Some(position) = self
            .queue
            .iter()
            .position(|queued| &queued.request.id == id)
        else {
            return false;
        };
        self.queue.remove(position);
        true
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
    role: Role,
    active_available: bool,
    fallback_available: bool,
    override_choice: Option<SubscriptionChoice>,
    active_coders: u32,
    max_concurrent: u32,
) -> Option<SubscriptionChoice> {
    let available = |choice: SubscriptionChoice| match choice {
        SubscriptionChoice::Active => active_available,
        SubscriptionChoice::Fallback => fallback_available,
    };

    if let Some(override_choice) = override_choice {
        return available(override_choice).then_some(override_choice);
    }

    let preferred = match role {
        Role::Planner | Role::Reviewer => SubscriptionChoice::Active,
        Role::Coder => {
            let active_coder_limit = (max_concurrent / 2).max(1);
            if active_coders < active_coder_limit {
                SubscriptionChoice::Active
            } else {
                SubscriptionChoice::Fallback
            }
        }
    };
    let other = match preferred {
        SubscriptionChoice::Active => SubscriptionChoice::Fallback,
        SubscriptionChoice::Fallback => SubscriptionChoice::Active,
    };

    if available(preferred) {
        Some(preferred)
    } else if available(other) {
        Some(other)
    } else {
        None
    }
}
