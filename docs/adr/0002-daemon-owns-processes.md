# ADR 0002: The daemon owns processes, state and the socket

- **Status:** Accepted (v1.0)

## Context

Agent sessions should keep running when the GUI window is closed, and multiple clients (GUI, CLI,
bar widget focus) need a consistent view of projects, sessions and history.

## Decision

`hived` is a per-user daemon started by a systemd user unit (or `hive-cli up`). It exclusively
owns pi processes, the SQLite database and the unix socket (0600) in
`$XDG_RUNTIME_DIR/hive/hived.sock`. `hive` (GUI) and `hive-cli` are clients that speak JSONL over
that socket; the GUI never spawns pi and never opens the database.

## Consequences

- Closing the window does not stop sessions; restarting the GUI reconnects to the same daemon.
- The daemon has no network listeners and runs without root.
- Process-group supervision ensures pi children and their descendants are terminated and reaped on
  daemon shutdown or crash.
- The UI state is reconstructible from `state.snapshot` plus events with `seq` and resync.
