# ADR 0010: Terminal backend uses libc::forkpty instead of iced_term

- **Status:** Accepted (v1.0, M6/T21)

## Context

The v1 plan's stack line named `iced_term` 0.8 (+ `alacritty_terminal`, `portable-pty`) for the
shell tab. On implementation, `iced_term`'s API was unstable against Iced 0.14, it is Linux-only
anyway, and only a shell pane with plain-text screen output was needed for the manual shell tab
(not a full agent terminal, see ADR 0001/0003).

## Decision

Implement the shell pane in `hive-term` directly on `libc::forkpty`, keeping the PTY/process-group
logic isolated from `hive-ui`. The child becomes a session leader with a controlling terminal
(environment and absolute shell path are prepared in the parent before fork; only
chdir/execve/_exit run in the child). The pane supports write, `send_line`, resize via PTY window
size, bounded plain-text screen capture (64 KiB cap) and idempotent close/drop that kills the
whole session/process group. This explicitly deviates from the plan's `iced_term` stack note; no
`iced_term`/`alacritty_terminal`/`portable-pty` dependency is used.

## Consequences

- Fewer dependencies and no exposure to unstable third-party terminal widget APIs; builds remain
  Linux/Wayland-only.
- The shell tab renders plain text rather than a full terminal emulator: cursor addressing, full
  screen modes and rich escape sequences are not emulated. Documentation states this honestly.
- If a richer terminal is needed later, the backend can be replaced behind `hive-term` without
  touching session/daemon code.
- Drop/close semantics are covered by PTY tests (no leaked shell/descendants).
