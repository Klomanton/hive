# ADR 0012: Pipeline orchestration modes and fix rounds

- **Status:** Superseded by ADR 0014 (stepper and hive-side orchestration removed)

## Context

Pipelines can be driven either by a pi planner preset (inside pi via subagents) or by hive itself
orchestrating planner/coder/reviewer sessions. Both need clear contracts for plans, review
verdicts and retries without unbounded loops.

## Decision

Support two modes selected by `[pipelines].default_mode` (`inside` | `hive`):

- **Inside pi:** hive runs the planner preset in one pi session and renders a stepper from
  `subagent` tool calls; the reviewer verdict is parsed from assistant text (`VERDICT: APPROVE` /
  `VERDICT: REQUEST_CHANGES`, last verdict line wins) and highlighted.
- **Hive orchestration:** a state machine `plan -> parallel coders -> reviewer -> fix rounds`.
  The plan contract is numbered tasks (`1. Title`, `2) Title`) with optional indented bodies,
  with fallback parsing (markdown headings, then bullets). Each task gets a coder session; coders
  run in parallel up to `max_parallel_coders`; a failed coder is recorded in the report without
  aborting the run. On `VERDICT: REQUEST_CHANGES`, up to `max_fix_rounds` (default 2) fix rounds
  reuse the same coder session ids. Exceeding the limit finishes with a report and `Failed`.
  `run_orchestration` is the daemon integration seam exercised by fake-pi tests; v1 has no
  dedicated GUI trigger for it.

## Consequences

- Both modes share verdict parsing conventions and are testable against fake-pi scenarios.
- Pipeline runs are deterministic and bounded (fix rounds capped; failed coders isolated).
- Planner/reviewer/coder prompts and state are observable via the session event stream; inside-pi
  runs get the GUI stepper and verdict banner.
