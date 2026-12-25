# ADR 0006: Tracker writes require explicit confirmation, rate limiting and audit

- **Status:** Accepted (v1.0)

## Context

Automated agents could mutate external task trackers (status, comments, time) accidentally or in
bursts that violate provider rate limits. Reading tracker data is lower risk; writing is not.

## Decision

All module mutations go through an explicit confirmation flow: the GUI presents the action spec
(fields, dry-run payload preview), the user confirms or cancels, and only confirmed actions reach
`ModuleHost`/the module's `perform`. Actions run sequentially in an `ActionQueue` with a sliding
per-action rate limit, idempotency keys backed by a unique database index, and audit rows in
`module_actions`. Cancelling never writes. Reading/caching has no such gate.

## Consequences

- No tracker or external write happens without an explicit user action.
- Dry-run preview never triggers a mutating call; duplicate submissions with the same idempotency
  key do not duplicate the action.
- Rate limits pause the queue instead of failing actions, and audit history is queryable in
  SQLite.
