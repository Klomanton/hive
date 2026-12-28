# ADR 0016: Live session status from pi's OSC 7501 program status

- **Status:** Accepted (follows ADR 0014)

## Context

After ADR 0014 every session is an interactive `pi` TUI in a PTY, and the console supervisor
only saw spawn and exit: a session stayed in `running` for its whole life, even while pi was
blocked on a dialog, idle between runs, finished waiting for the user, or had reported a provider
error inside the still-running process. The session badge, `status.json` counts and the
`waiting_user` notification could not reflect the real state of a run.

pi already reports its internal state as an OSC 7501 program status sequence
(`ESC ] 7501 ; state=<state>[:app=pi][:msg=<base64 utf8>] ST`, BEL also accepted) on its console
output, but normally only after a terminal support query; hive owns the PTY and consumes that
output itself.

## Decision

- Spawn every console pi with `PI_PROGRAM_STATUS=1` in its environment so pi emits OSC 7501
  reports directly, without waiting for a support query/reply.
- Parse the byte stream incrementally in the daemon PTY reader thread
  (`hive-daemon/src/program_status.rs`): the parser survives sequences split across arbitrary
  read chunks, skips foreign OSC sequences, drops oversize payloads and ignores `clear` and
  unknown states.
- Send each decoded report to the daemon actor as `Update::ProgramStatus` tagged with the
  session pid; the actor ignores reports from an exited/replaced pid and any report that arrives
  after a terminal state, so a late message can never resurrect `stopped`/`error`.
- Map the report to a session state:

  | pi OSC 7501 state | session state | notes |
  |---|---|---|
  | `working` | `running` | |
  | `blocked` | `waiting_user` | pi blocked on a dialog |
  | `done` | `waiting_user` | run finished, waiting for the user |
  | `error` | `waiting_user` | `msg` (or a default text) persisted as `last_error`, warn log |
  | `idle` | `idle` | process alive, no run in progress |
  | `clear`, unknown | unchanged | ignored |

- `error` also writes `last_error` and logs a `warn` line; every accepted transition persists the
  state, publishes a `session.state` event and refreshes `status.json`.
- These transitions are non-terminal: they never release concurrency scheduler slots and never
  mark the console as dead; only process exit, abort or close ends the session.

## Consequences

- Session statuses, tab/sidebar badges, `status.json` counts and `waiting_user` notifications now
  reflect pi's real state (working, idle, blocked/done/error).
- `done` and `compacting` remain enum values for compatibility but are still never emitted: a
  finished run is `waiting_user`, and compaction is not reported as a separate hive state.
- An older pi without OSC 7501 support degrades gracefully: the session stays in `running` until
  the process exits.
- Provider errors are classified only from pi's short `msg` line of an `error` report; the 24 h
  quota-error log is not populated from it, so quota badges still depend on other sources (spec
  §10).
