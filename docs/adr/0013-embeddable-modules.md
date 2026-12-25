# ADR 0013: Embeddable source modules instead of built-in trackers

- **Status:** Accepted (v1.0, M4/T72–T74)

## Context

Tracker integrations (Nexus, Trello) change independently and may be added later. Baking tracker
logic into the daemon core would spread conditionals, couple release cycles, and risk a failing
tracker affecting sessions.

## Decision

Define an embeddable module contract in `hive-mod-api` (`Module`, `Item`, `ActionSpec`,
`FieldSpec`, `SideEffect`, `Health`, `Registry`) and load modules through `ModuleHost`. Core code
must not branch on concrete tracker ids. v1 ships only the statically registered demo module
(`hive-mod-demo`); Nexus and Trello are modules for v1.1. Module calls are isolated off the
daemon task with a 3 s timeout and panic recovery; items are cached in `module_items` (60 s TTL,
stale fallback), and confirmed writes run through `ActionQueue` with rate limiting, idempotency
keys and `module_actions` audit.

## Consequences

- A broken or hanging module only degrades its own tab (`modules.state`/`last_error`); sessions
  and other modules keep working.
- Adding a tracker in v1.1 is implementation of the contract plus registry/config wiring, without
  changing daemon/session logic.
- The demo module exercises the full fetch/cache/dry-run/confirm/audit path in tests.
- UI tabs are generated from the universal module model (groups, filters, actions, Run agent).
