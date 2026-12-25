# ADR 0011: Concurrency scheduler with FIFO queued sessions

- **Status:** Accepted (v1.0, M5/T20)

## Context

Running many parallel pi processes (several sessions per project, multiple coders in a pipeline)
must stay within resource limits and respect subscription routing without silently dropping or
overloading sessions.

## Decision

`hive-core::scheduling::Scheduler` enforces `general.max_concurrent_sessions` (default 3) and
keeps excess session requests in a FIFO `queued` state in the daemon. A queued session has a
persisted session row but no pi process until a slot frees on a terminal transition, abort or
close; the queue head starts next without skipping. Prompt/resume of an inactive session that
would exceed the limit is refused with a readable `invalid_request` without changing state, and
resuming a queued session removes it from the queue. `assign_choice` records role/subscription
routing (`Planner`/`Reviewer` prefer active, `Coder` spreads by threshold, manual `subscription`
override wins when available) as metadata only, consistent with ADR 0008.

## Consequences

- Process count and memory stay bounded by configuration; `state.snapshot` exposes `counts.queued`.
- Queue starts are ordered and observable via events; duplicate submits do not corrupt counters.
- Routing metadata never triggers automatic model switching; unknown subscription metadata is
  treated as available.
