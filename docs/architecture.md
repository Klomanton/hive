# hive architecture

This document describes how v1.0 of hive is put together: the crate map and dependency
direction, the process/IPC model, the console PTY integration with pi, the data model and paths,
concurrency, source modules, notifications and the bar, degradation rules, and the test
architecture. The normative behaviour is in [spec-v1.md](spec-v1.md); key decisions are recorded
in [docs/adr/](adr/).

## 1. Overview and crate map

hive is a per-user desktop workspace for pi agent sessions. The daemon (`hived`) is the single
owner of state and child processes; the GUI (`hive`) and the CLI (`hive-cli`) are clients that
talk to it over a unix socket with JSONL. There is no network listener.

Crate dependency direction (runtime dependencies, verified against each crate's
`Cargo.toml`):

```
no workspace crates: hive-core, hive-ipc, hive-mod-api, hive-term, hive-testkit
hive-store     -> hive-core
hive-mod-demo  -> hive-mod-api
hive-daemon    -> hive-core, hive-ipc, hive-store, hive-mod-api, hive-mod-demo, hive-term
hive-cli       -> hive-core, hive-ipc
hive-ui        -> hive-core, hive-ipc, hive-mod-api, hive-term (Iced 0.14 + vt100)
```

`hive-ipc` and `hive-mod-api` depend only on serde/thiserror/toml, not on `hive-core`;
`hive-term` depends on libc/thiserror and `hive-testkit` is standalone (fixtures/fake-console,
fake-pi).
Dev-dependencies are not part of this graph (`hive-ui` adds `hive-daemon`,
`hive-mod-demo` and `hive-testkit` for its daemon/UI tests).

- `hive-core` is the bottom domain layer: types (`Project`, `SessionId`, `SessionState`,
  `ModelRef`, `SessionSummary`), `Config` (`config.toml`), XDG `Paths`, subscription metadata
  (`subs`) and the concurrency `Scheduler` (`scheduling`). It depends on no other workspace crate
  and does **not** depend on the store or any UI/daemon crate.
- `hive-store` owns SQLite (rusqlite with the bundled SQLite), migrations driven by
  `PRAGMA user_version`, repositories for projects, sessions, events, module metadata, cached
  module items, module action audits and tracker writes, and busy retries (WAL).
- `hive-ipc` is the daemon <-> client contract: wire records (`hello`, request/response), method
  and event name tables, error codes, `seq` helpers and protocol version checking. It depends
  only on serde/thiserror.
- `hive-mod-api` defines the embeddable module contract (`Module`, `Item`, `ActionSpec`,
  `FieldSpec`, `SideEffect`, `Health`, `Registry`, idempotency keys). `hive-mod-demo` implements
  the demo module against that contract.
- `hive-daemon` is the `hived` binary plus library: tokio actor over the unix socket, console
  supervisor (`RawPty` per session, 512 KiB output ring), event bus with `seq` plus ephemeral
  `session.output`, notifications/status file, source module host/cache/action queue,
  subscription status and shell-independent service lifecycle.
- `hive-cli` is the `hive-cli` binary: shell-level lifecycle (`up`, `down`), `status [--json]`,
  `projects`, `sessions`, `send`, `focus`, `events`, and `doctor [--json]` diagnostics
  (read-only database inspection, config/paths/socket/pi/subs/modules/trackers checks).
- `hive-ui` is the library crate behind the GUI binary `hive`: pure view models (`projects`,
  `sessions`, `console`, `history`, `modules`, `subs`, `terminal`, `action_dialog`), Iced views
  under `views/`, the `vt100` console canvas (`views/console.rs`, Orca terminal palette),
  theme/style, i18n constants, headless test helpers, and the daemon/local client. The GUI binary
  is named `hive`, not `hive-ui`.
- `hive-term` isolates PTY process handling from the UI on `libc::forkpty`: `RawPty` (raw byte
  stream used by `hived` for interactive `pi` console sessions) and `TerminalPane` (shell tab with
  plain-text screen output, see ADR 0010).
- `hive-testkit` provides `fake-console` (interactive PTY stand-in for `pi`), the legacy
  `fake-pi` JSONL binary, `fake-module` (external module process fixture), fixture/JSON helpers
  and `SandboxEnv` for isolated tests; only test targets use it.

## 2. Process and IPC model

- `hived` is a per-user daemon started by the systemd user unit (`contrib/systemd/hived.service`)
  or `hive-cli up` when no socket is present. It listens only on
  `$XDG_RUNTIME_DIR/hive/hived.sock` (mode 0600) and writes a `.pid` file next to it.
- The GUI never spawns pi and never opens the SQLite database; it only talks to the daemon over
  the unix socket. Closing the GUI leaves sessions running; reopening it reconnects to the same
  daemon. If the socket is absent, the GUI opens in local mode and shows a one-line status
  (`Daemon is not running — working locally`); it does not start the daemon itself (start it
  via the systemd user unit or `hive-cli up`).
- Wire format: `SOCK_STREAM` unix socket, one JSON object per line (`\n` terminated; a trailing
  CR is tolerated on read). Requests are `{"id","method","params"}`; responses are
  `{"id","result"}` or `{"id","error":{"code","message"}}`; events are
  `{"event","data",...}` records.
- Handshake: the first exchange is `hello` (`client`, `version`, `protocol`) returning the
  protocol version and daemon version. A client with a different major protocol version
  disconnects with a readable error.
- Events carry a monotonic `seq`. `events.subscribe` accepts `since` and replays retained events
  from an in-memory ring (`EVENT_RING_CAP = 1000`). When a client detects a `seq` gap it requests
  `state.snapshot` and resubscribes from the snapshot `seq`, so it never duplicates or loses
  messages silently.
- Shutdown: `daemon.shutdown` (or SIGTERM) stops accepting clients, terminates child pi process
  groups (`SIGTERM`, then `SIGKILL` after a grace period) and reaps processes so no orphans or
  zombies remain. Each pi process is spawned in its own process group/session so the whole tree
  can be killed together.

## 3. Console PTY integration with pi

- Spawning: one interactive `pi` TUI process per agent session on a `RawPty` (`libc::forkpty`,
  window size set before exec), with `cwd` set to the project directory and
  `TERM=xterm-256color`/`COLORTERM=truecolor` defaults. The command line is `--session-id
  <hive-session-uuid>` (or `--session <path>` for resume when the stored pi session file exists),
  optional `--name`, `--model`, `--thinking`, `--preset`, `--session-dir`,
  `[pi].extra_args`, then `-- <initial_prompt>` when a prompt is supplied. There is no
  `--mode rpc`.
- Defaults: `sessions.create` uses `[general] default_model/default_thinking/default_preset`
  unless the request overrides model/thinking/preset.
- Transport: raw PTY bytes. The daemon keeps a 512 KiB per-session output ring with a monotonic
  chunk `seq`; `sessions.terminal` returns the base64 ring snapshot plus `seq`, `cols`, `rows`,
  `alive` and `state`. Live chunks are published as ephemeral `session.output` events (base64
  `data`, `seq`, no envelope `seq`, not stored in the replay ring). `sessions.input` writes raw
  base64 bytes to the PTY and `sessions.resize` updates the PTY/ring dimensions.
- Supervision: reader and waiter threads send pid-tagged
  `Update::{Output,ProgramStatus,Exited}` to the actor; stale updates from a replaced process are
  ignored. Spawn moves the session `Starting -> Running`; while the process lives, the reader
  thread parses pi's OSC 7501 program status reports (pi is spawned with `PI_PROGRAM_STATUS=1`)
  and updates the non-terminal state (`working -> running`, `idle -> idle`, `blocked`/`done`/
  `error -> waiting_user`, with an `error` message saved as `last_error`, ADR 0016). These live
  transitions never release a concurrency slot. Process exit with code 0 becomes `stopped`,
  nonzero exit or signal becomes `error` with `last_error`; abort/close kill the process group
  (`SIGTERM`, then `SIGKILL`). Queued sessions start when a slot frees.
- Compatibility methods: `sessions.prompt`, `sessions.steer` and `sessions.follow_up` write
  `text + \r` to the PTY; `sessions.messages` always returns `{"messages": []}`;
  `sessions.set_model`, `sessions.set_thinking` and `sessions.rename` update store metadata only.
- Not present: JSONL RPC framing, extension UI request dialogs/`sessions.ui_response`, structured
  message/tool events, and pipeline reconstruction (see ADR 0014).

## 4. Data model, configuration and paths

- Configuration: `~/.config/hive/config.toml` (overridable via `HIVE_CONFIG_DIR`). Sections:
  `[general]` (`project_roots`, `max_concurrent_sessions`, `default_model`, `default_thinking`,
  `default_preset`, `ui_policy`), `[pi]` (`binary`, `agent_dir`, `extra_args`),
  `[notifications]` (`enabled`, `only_when_unfocused`, `on`), `[bar]` (`status_file`),
  `[modules]` (`enabled`, per-module tables such as `[modules.demo]`, and external module launch
  tables `[modules.external.<id>]` with `command`, `args`, `env`), `[pipelines]` (parsed for
  compatibility; hive-side orchestration is removed). Config validation rejects secret-like keys
  (token/password/secret/key with a value); credentials stay in external files and only their
  paths are known.
- Files: database `~/.local/share/hive/hive.db` (WAL, plus `-wal`/`-shm`), logs
  `~/.local/share/hive/logs/hived.log` (10 MB × 5 rotation), socket
  `$XDG_RUNTIME_DIR/hive/hived.sock`, bar snapshot `~/.local/state/hive/status.json`, focus
  contract `~/.local/state/hive/focus.json` (with legacy `focus` session-id file as fallback),
  GUI tab state `~/.local/state/hive/ui-state.json`, and pi's own session files under
  `~/.pi/agent/sessions/` (never written by hive).
- SQLite schema (migrations by `PRAGMA user_version`, additive/forward-compatible):
  - `projects(path PK, name, added_at, last_used_at)`;
  - `sessions(id PK, project_path, title, preset, model, thinking, state, pi_session_id,
    pi_session_file, created_at, updated_at, ended_at, last_error)`;
  - `events(id PK, session_id, kind, payload, ts)`;
  - `modules(id PK, version, enabled, config, last_error)`;
  - `module_items(module, item_id, payload, fetched_at, PK(module,item_id))`;
  - `module_actions(id PK, module, item_id, action, status, idempotency_key, request, response,
    ts)` with a unique partial index on non-null `idempotency_key`;
  - `tracker_writes(...)` (v1 audit table) and `settings(key PK, value)`.
- Session text is owned by pi (`~/.pi/agent/sessions/*.jsonl`); hive keeps metadata and an index
  in SQLite so the history list, search and resume work without scraping pi files. Missing pi
  session files degrade to a visible marker while the console opens a fresh pi session.
- `status.json` is an atomic (temp + rename) snapshot throttled to at most one write per second
  and refreshed by a 5 s heartbeat: `updated_at`, `daemon {pid, version}`, `counts {running,
  waiting, error, queued}`, `sessions [{id, project, title, state, since}]`, and `subs {active,
  fallback, checked_at}`.

## 5. Concurrency scheduler and queued sessions

- `hive-core::scheduling::Scheduler` enforces `general.max_concurrent_sessions` (default 3) with
  a FIFO queue. `submit` either returns `Decision::Start` with a subscription choice or
  `Decision::Queue`; queued sessions are persisted in state `queued` and do not spawn a pi
  process until a slot frees.
- Slots are released on any terminal transition, abort, or close; the head of the queue then
  starts in FIFO order (no queue jumping). Prompt/steer and resume of an inactive session at the
  limit are refused with a readable `invalid_request` without changing state; resuming a queued
  session removes it from the queue. Duplicate submits for an active or queued id do not
  double-count.
- Role/subscription routing (`Planner`, `Coder`, `Reviewer`) is **metadata only** in v1: Planner
  and Reviewer prefer the active subscription, coders spread between active and fallback by a
  threshold, and a manual `sessions.create` `subscription` override wins when that subscription is
  available. The daemon records the choice and never switches models automatically (spec §10);
  unknown subscription metadata is treated as available so sessions are not blocked.

## 6. Removed RPC features (console-only mode)

The earlier RPC mode (`pi --mode rpc`, crate `hive-pi`), native chat/markdown timeline,
extension-UI prompt dialogs and `sessions.ui_response`, model/thinking pickers, pipeline
stepper/verdict banner and hive-side orchestration (`hive-core::orchestrator`,
`hive-daemon::orchestrator_task`) were removed (ADR 0014). `[pipelines]` remains parsed for
config compatibility. A planner preset can still be used by setting `[general] default_preset`
(e.g. `planner`); pi renders its own pipeline UI inside the console.

## 7. Source modules

- Kernel code never branches on a concrete tracker id. External sources implement the
  `hive-mod-api::Module` contract (`id`, `version`, `display_name`, `capabilities`, `fetch`,
  `describe`, `actions`, `perform`, `configure`, `health`) and are registered in a `Registry`.
  The daemon statically registers only `hive-mod-demo`; in addition it loads external module
  processes from `[modules.external.<id>]` (`command`, `args`, `env`) through the JSON-lines
  stdio adapter `ExternalModule` (`hive-daemon/src/modules/external.rs`): lazy process start,
  `hello` handshake with `apiVersion` matching, a 3 s deadline per call, and kill + lazy respawn
  on timeout/crash. `[modules] enabled` selects active modules; disabled modules are never
  spawned. The wire protocol is documented in [module-protocol.md](module-protocol.md), with the
  decision in [ADR 0017](adr/0017-external-module-processes.md); Nexus and Trello are v1.1
  modules built on it.
- Isolation: `ModuleHost` runs every module call off the daemon task with a hard 3 s timeout and
  panic recovery (`catch_unwind`). A hanging, failing or panicking module marks only its own tab
  as `Error`, records `last_error` in memory and the `modules` table, and publishes a
  `modules.state` event; sessions and other modules continue unaffected.
- Cache: `ModuleCache` stores successful fetches in `module_items` with a 60 s TTL. Fresh
  snapshots are served without calling the module; filters are applied on read. A failed refresh
  falls back to the stale snapshot with a readable error.
- Actions: `ActionQueue` runs module mutations sequentially in submit order, with a sliding
  one-minute rate-limit window per `(module, action)` (`ActionSpec::rate_limit_per_min`), dry-run
  support that never mutates, daily idempotency keys backed by the unique index, and audit rows in
  `module_actions` (`proposed | confirmed | done | failed | skipped`). The GUI builds a dialog
  from `ActionSpec`, previews the dry-run payload, and only confirms on explicit user action;
  cancelling sends nothing.
- Demo module: 20 fixture items (including `demo-error` for intentional error display), actions
  `status.in_progress`, `status.review`, `comment`, limit 5/min.

## 8. Console and shell PTY backend

`hive-term` implements both PTY paths on `libc::forkpty` with the child as a session leader and
only chdir/execve/_exit after fork:

- `RawPty` (`src/console.rs`): used by `hived` for each interactive `pi` console session. It sets
  the PTY window size before exec, exposes the raw byte stream (`reader()` dup, `write`, `resize`),
  reports `RawExit::{Exited,Signaled}` and kills the whole session/process group (`SIGTERM`, then
  `SIGKILL` after 2 s); `close()` is idempotent and `Drop` kills the child. The daemon PTY reader
  thread feeds every read chunk through the incremental OSC 7501 program status parser
  (`hive-daemon/src/program_status.rs`, ADR 0016) and forwards each report as a pid-tagged
  `Update::ProgramStatus` so the session state follows pi's live `working`/`idle`/`blocked`/`done`/
  `error` state while the process is alive.
- `TerminalPane`: used by the GUI shell tab, with a bounded plain-text screen buffer (64 KiB),
  not a full terminal emulator for the shell tab (ADR 0010). The GUI `Terminal` page owns shell
  tabs independently from agent sessions and the daemon.

The GUI session console (`hive-ui/src/console.rs` + `views/console.rs`) feeds the `vt100` parser
from `sessions.terminal` replay and live `session.output` chunks, encodes keyboard input for
`sessions.input`, and draws the screen on an Iced canvas in the Orca terminal palette
(background `#101116`, foreground `#00a2ff`, cursor `#9dff00`, ANSI 0-15 + 256/24-bit colors)
independent of the app light/dark theme.

## 9. Notifications, focus and bar

- Notifications fire on configured transitions (`waiting_user`, `done`, `error` by default; in
  console sessions `waiting_user` fires from pi's OSC 7501 `blocked`/`done`/`error` status and
  `stopped`/`error` on process exit) with a 30 s per-`(session_id, state)` dedup window.
  Suppression applies only when the window reports focused **and** the session is the active tab.
- Focus is file-based: the GUI atomically writes `state_dir/focus.json` (`focused` and active
  session id); the daemon reads it before each state transition and accepts the legacy
  `state_dir/focus` file as fallback.
- Persisted GUI tab state is file-based: the GUI atomically writes `state_dir/ui-state.json`, a
  versioned JSON envelope (`version`, ordered `tabs` session-id list, `active` session id). On the
  first daemon snapshot after startup it restores exactly those tabs in that order with that
  active tab, including tabs whose sessions stopped while the window was closed; live sessions
  missing from the saved list are appended, unknown/removed ids are pruned with a stale `active`
  falling back to a valid tab. A missing, corrupt or unknown-version file restores all live
  sessions as before; local (no daemon) mode never writes the file.
- `status.json` feeds the Omarchy QML bar widget (`contrib/omarchy/plugins/klomanton.hive/`),
  which polls every 2 s, shows running/waiting/error counts, hides itself when the snapshot is
  missing or older than 10 s, sanitises all strings and session ids before display, and focuses a
  session via `hive-cli focus <session_id>` on click. The QML defaults its status path to
  `$XDG_STATE_HOME/hive/status.json` (falling back to `$HOME/.local/state/hive/status.json`) and
  can be pointed at another file via its `statusFile` property. Before invoking the CLI the QML
  allows only session ids matching `/^[A-Za-z0-9._-]+$/`; `hive-cli focus` itself validates that
  the session exists via `sessions.list` before writing the focus file.

## 10. Degradation rules

- pi not found: GUI shows a banner/instruction; session spawn fails into `error` with
  `last_error`; projects and history remain usable.
- Missing `~/.pi/agent/auth.json`: session still starts; the first provider error is shown as-is.
- Module init failure: module marked unavailable; daemon and sessions unaffected.
- Module hang/crash: 3 s timeout/panic recovery; only that source tab shows `Error` with
  `last_error`, cached items remain if present.
- Network/provider failure: shown in pi's TUI (hive does not parse provider output); known quota
  errors badge the active subscription; trackers serve the cached snapshot.
- Occupied socket / another daemon: client connects to the existing daemon; wrong protocol
  version gives a readable error and exits.
- SQLite busy: retries with backoff up to 2 s, then a readable error without losing sessions.
- Disk full: session marked `error` with the cause; event recording degrades to memory where
  possible.
- Deleted pi session file: history shows a "history unavailable" marker; the console starts a new
  pi session when resumed.
- Terminal spawn failure: the shell tab is created with `pane: None` and shows the error; a failed
  console spawn marks the session `error` with `last_error` instead of crashing the UI.

## 11. Test architecture

- `hive-testkit` provides `fake-console` (PTY stand-in for interactive `pi`: ANSI banner,
  `echo:<line>`/`exit`/`fail`/`size`, optional argv/cwd/TERM recording), the older `fake-pi`
  JSONL binary kept for testkit scenario tests, `fake-module` (external module process speaking
  `docs/module-protocol.md`), fixture files and `SandboxEnv`. `SandboxEnv` sets
  `HIVE_CONFIG_DIR`, `HIVE_DATA_DIR`, `HIVE_STATE_DIR`, `HIVE_RUNTIME_DIR`, `HOME` and XDG
  variables to a temporary directory and serializes environment mutation, so daemon/CLI/UI tests
  never touch real user state.
- Layers:
  - unit/contract tests in `hive-core`, `hive-ipc`, `hive-mod-api`, `hive-mod-demo`,
    `hive-testkit`;
  - store tests in `hive-store` (idempotent migrations, CRUD, busy retry, upgrade v1→v2);
  - PTY backend tests in `hive-term`: `tests/console.rs` covers `RawPty` raw ANSI output,
    `TERM`/`COLORTERM` defaults and overrides, input, resize, exit codes/signals, kill/group
    cleanup and idempotent close; `tests/terminal.rs` covers the plain-text shell `TerminalPane`;
  - daemon e2e over a real unix socket with fake-console in `hive-daemon` (`console_e2e.rs`,
    `supervisor_console.rs`: replay ring/ephemeral output, argv/config defaults, input/resize,
    exit states, abort/close/resume, queued sessions, stale-update guards) plus lifecycle,
    events/seq resync, shutdown child cleanup, notifications/focus, subs, modules and concurrency;
  - CLI and packaging/release contract tests in `hive-cli`;
  - UI view-model tests and **headless Iced** tests in `hive-ui`: view elements are materialized
    with `iced::advanced::widget::Tree::new` (tiny-skia + Wayland features, no window, GPU or
    compositor) to assert the real widget tree and node counts; `console.rs` unit tests cover
    the vt100 key encoder and grid sizing, `console_view.rs` covers palette/canvas rendering, and
    `orca_style.rs` covers the Orca tokens;
  - shell PTY tests in `hive-term` (`echo $PWD`, output ordering, resize, close/drop process
    cleanup).
- `scripts/test-foundation.sh` is the CI gate (`cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`). The CI
  workflow runs the same checks and an explicit `cargo build --workspace --release`.
  `scripts/test-spec.sh` reports passed=0 failed=0 for every task in v1.0 (no
  `#[ignore = "blocked by Tn"]` skeletons remain) and always exits 0.
