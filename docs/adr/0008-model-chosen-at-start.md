# ADR 0008: Model is chosen at session start; no automatic subscription switching

- **Status:** Accepted (v1.0)

## Context

Provider subscriptions and routing live in pi's extension configuration
(`pipeline-model-cache.json`, `pipeline.json`). Automatically switching models or providers inside
hive could surprise users, diverge from pi's routing, and make failures hard to attribute.

## Decision

The model is selected when a session starts (configured default plus optional `--model` and
thinking level, changeable manually via `set_model`/`set_thinking_level` or the GUI pickers).
hive displays active/fallback subscription status and provider readiness (`pi auth check`,
throttled to 60 s), but v1 never switches subscription automatically. The `Scheduler`'s
role/subscription choice is stored and exposed as routing metadata only; unknown subscription
information is treated as available so sessions are not blocked.

## Consequences

- Switching subscription/model remains an explicit user action.
- Subscription status is observability, not an automation engine; automatic switching is left to
  pi extensions/user choice.
- Quota errors surface with a readable reason and badge rather than triggering silent model
  substitution.
