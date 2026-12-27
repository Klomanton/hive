# ADR 0014: Console-only sessions replace RPC and dialog mode

- **Status:** Accepted (v1.0, Tasks C1–C3; supersedes ADR 0001 and replaces the RPC/native-chat parts of the v1.0 spec)

## Context

ADR 0001 chose `pi --mode rpc` with native chat rendering, extension UI dialogs and pipeline
reconstruction. In practice the interactive `pi` TUI is the desired agent experience: it owns
its own prompts, dialogs, tool rendering, model picker and pipeline output. Re-implementing those
in hive duplicated pi's UI and coupled hive to pi's RPC event format.

## Decision

Run every agent session as an interactive `pi` TUI in a PTY owned by `hived`:

- `hive-term::RawPty` (forkpty, winsize before exec, raw byte stream, 512 KiB daemon output ring);
- IPC methods `sessions.terminal` (base64 replay snapshot + `seq`/`cols`/`rows`/`alive`/`state`),
  `sessions.input` and `sessions.resize`; ephemeral `session.output` events without envelope
  `seq`; `sessions.prompt/steer/follow_up` write `text + \r` to the PTY and `sessions.messages`
  returns an empty list for compatibility;
- GUI console tabs render the `vt100` screen on an Iced canvas in the Orca terminal palette
  (background `#101116`, foreground `#00a2ff`, cursor `#9dff00`) independent of the app
  light/dark theme; keyboard events are encoded to PTY bytes;
- model, thinking and preset defaults come from `[general] default_model/default_thinking/
  default_preset` and `pi.extra_args`; `sessions.set_model`/`set_thinking`/`rename` update store
  metadata only.

Remove `hive-pi`, `pi --mode rpc`, the native chat/markdown timeline, extension UI prompt dialogs
and `sessions.ui_response`, model/thinking pickers, pipeline stepper/verdict UI and hive-side
orchestration (`hive-core::orchestrator`, `hive-daemon::orchestrator_task`). `[pipelines]` stays
parsed for config compatibility; a planner preset still works as a normal console session.

## Consequences

- One rendering path (the PTY terminal) handles prompts, dialogs, tool calls and pipelines;
  hive no longer parses pi's RPC protocol or classifies provider errors from events.
- Session states produced by the console supervisor are `starting -> running -> stopped | error`
  (plus `queued`/`interrupted`); `waiting_user`/`done`/`compacting` remain in the enum for
  compatibility but are not emitted.
- Tests use `fake-console` in a PTY instead of fake-pi RPC scenarios; `hive-term` gains `RawPty`
  tests and `hive-ui` gains `vt100` console/key-encoding/canvas tests.
- Trade-offs: console output is raw bytes (replay bounded by the 512 KiB ring), provider quota
  errors are no longer auto-classified from events, and hive cannot offer structured chat search
  until it reads pi session files (planned later).
