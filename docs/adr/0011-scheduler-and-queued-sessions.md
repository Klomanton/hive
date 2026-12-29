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
resuming a queued session removes it from the queue. The limit is live-updatable through the
`settings.apply` IPC method: raising it immediately starts the queue head(s) into freed slots,
while lowering it keeps active sessions running and only delays new starts (no running session is
killed). The GUI Settings window saves the limit through `settings.apply` without a daemon
restart. `assign_choice` records role/subscription
routing (`Planner`/`Reviewer` prefer active, `Coder` spreads by threshold, manual `subscription`
override wins when available) as metadata only, consistent with ADR 0008.

## Consequences

- Process count and memory stay bounded by configuration; `state.snapshot` exposes `counts.queued`.
- Queue starts are ordered and observable via events; duplicate submits do not corrupt counters.
- Changing `max_concurrent_sessions` takes effect immediately without a daemon restart: raising it
  starts queued sessions into freed slots, lowering it never interrupts running sessions and only
  queues new/resumed ones until active slots drop below the new limit.
- A failing `settings.apply` leaves the Settings dialog open with a localized error and does not
  write `config.toml`.
- Routing metadata never triggers automatic model switching; unknown subscription metadata is
  treated as available.
