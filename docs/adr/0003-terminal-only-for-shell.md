# ADR 0003: Terminal is only for the manual shell tab

- **Status:** Superseded in part by ADR 0014 (agent sessions render in a console tab); terminal backend superseded in part by ADR 0010

## Context

The plan's stack listed a terminal widget for the shell tab (`iced_term`). Agents themselves are
rendered natively over RPC (ADR 0001), so a terminal emulator is only needed for interactive
manual shell work in a project directory.

## Decision

Provide a shell terminal tab per project, isolated from agent sessions and the daemon, always
running in the project's current directory. The terminal is never used to drive agents. The
backend choice for the PTY pane is recorded separately in ADR 0010.

## Consequences

- The shell tab can be closed, dropped or disabled without affecting the session UI or daemon.
- The GUI does not depend on agent state for terminal tabs, and terminal tabs remain independent
  of `SessionTabs`.
- Agent integration stays structured and testable via fake-pi.
