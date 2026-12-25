# Changelog

All notable changes to hive are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-23

First v1.0 release of the hive desktop workspace for pi agents (Linux/Wayland, MIT).

### Added

- **Workspace and projects**: Rust workspace with `hive-core`, `hive-store`, `hive-pi`, `hive-ipc`,
  `hive-daemon`, `hive-cli`, `hive-ui`, `hive-mod-api`, `hive-mod-demo`, `hive-term` and
  `hive-testkit`; project roots scanned from config; per-project add/remove and missing-directory
  markers; Ctrl+P project palette.
- **Daemon and IPC**: `hived` per-user daemon on a unix socket (JSONL protocol, `hello` handshake,
  `seq` event stream with resync, `state.snapshot`, graceful shutdown of pi process groups);
  systemd user unit `contrib/systemd/hived.service`.
- **GUI (`hive`, Iced 0.14)**: session tabs with status badges, native markdown chat with tool
  cards and streaming settle semantics, steer/follow-up queue, model and thinking-level pickers,
  Stop, history page with search/filters and resume, status details, Omarchy light/dark theme,
  empty states and pi-missing banner.
- **Sessions, statuses, notifications and subscriptions**: session state machine
  (`running`/`waiting_user`/`error`/`done`/`stopped`/`compacting`), blocking extension UI dialogs
  (`select`, `confirm`, `input`, `editor`) with FIFO queue and timeout, fire-and-forget extension
  UI notices, desktop notifications with dedup and focus suppression, file-based focus contract,
  atomic `status.json` snapshot with heartbeat, subscription status page with provider readiness
  checks and quota-error badges.
- **Source modules**: embeddable `hive-mod-api` contract, isolated `ModuleHost` (3 s timeout,
  panic recovery), SQLite item cache with stale fallback, demo module with fixtures and dry-run,
  confirmed action dialog/queue with rate limiting, idempotency and audit trail, universal module
  tab with "Run agent".
- **Pipelines**: inside-pi planner presets with `subagent` stepper and verdict highlighting;
  hive-side orchestration (numbered-plan parser with fallbacks, parallel coders, reviewer, fix
  rounds up to `max_fix_rounds`, failed-coder isolation) with the `run_orchestration` seam.
- **Concurrency**: `Scheduler` with `max_concurrent_sessions` limit and FIFO `queued` sessions;
  role/subscription routing metadata with manual override (no automatic model switching).
- **Shell tab**: `hive-term` PTY pane (`libc::forkpty`) with shell in the project directory,
  resize, closing/drop process-group cleanup, and GUI terminal tabs independent of sessions.
  Plain-text screen output (minimal PTY, not a full terminal emulator; see ADR 0010).
- **Bar widget**: Omarchy QML plugin `contrib/omarchy/plugins/klomanton.hive/` showing
  running/waiting/error counts, hiding when the daemon is absent/stale, focusing a session on
  click via `hive-cli focus`.
- **Packaging and release**: `contrib/PKGBUILD` (Arch package), `contrib/hive.desktop`,
  `contrib/hive.svg`, `contrib/systemd/hived.service`; README installation guide,
  `docs/architecture.md`, `docs/adr/` (ADR 0001–0013), this changelog, and CI workflow running
  `cargo fmt --all --check`, clippy, workspace tests and release build.

### Known limitations

See [README.md](README.md#known-limitations) for the full v1.0 scope notes, including:
subscriptions are display-only (no automatic switching), attachments/images are not displayed in
chat, no worktree or branch support in v1 (planned v1.1), Nexus/Trello modules are v1.1 (only the
demo module ships), no in-app diff review/commit/push, no full-text search/export, English-only
UI, Linux/Wayland single-user only, no dedicated GUI trigger for hive-side orchestration, and a
minimal plain-text PTY shell backend.

[0.1.0]: https://github.com/Klomanton/hive/releases/tag/v0.1.0
