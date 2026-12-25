# hive architecture

This document describes how v1.0 of hive is put together: the crate map and dependency
direction, the process/IPC model, the pi RPC integration, the data model and paths, concurrency
and pipelines, source modules, notifications and the bar, degradation rules, and the test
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
hive-pi        -> hive-core
hive-mod-demo  -> hive-mod-api
hive-daemon    -> hive-core, hive-ipc, hive-pi, hive-store, hive-mod-api, hive-mod-demo
hive-cli       -> hive-core, hive-ipc
hive-ui        -> hive-core, hive-ipc, hive-pi, hive-mod-api, hive-term (Iced 0.14)
```

`hive-ipc` and `hive-mod-api` depend only on serde/thiserror/toml, not on `hive-core`;
`hive-term` depends on libc/thiserror and `hive-testkit` is standalone (fixtures/fake-pi).
Dev-dependencies are not part of this graph (`hive-ui` adds `hive-daemon`,
`hive-mod-demo` and `hive-testkit` for its daemon/UI tests).

- `hive-core` is the bottom domain layer: types (`Project`, `SessionId`, `SessionState`,
  `ModelRef`, `SessionSummary`), `Config` (`config.toml`), XDG `Paths`, subscription metadata
  (`subs`), the concurrency `Scheduler` (`scheduling`) and the orchestration state machine
  (`orchestrator`). It depends on no other workspace crate and does **not** depend on the
  store or any UI/daemon crate, so the orchestration reviewer `Verdict` lives in `hive-core`
  rather than `hive-pi`.
- `hive-store` owns SQLite (rusqlite with the bundled SQLite), migrations driven by
  `PRAGMA user_version`, repositories for projects, sessions, events, module metadata, cached
  module items, module action audits and tracker writes, and busy retries (WAL).
- `hive-pi` is the pi RPC client: spawn options, JSONL `FrameReader`/transport, typed commands
  and events, response correlation, session state machine, resume helpers, extension UI request
  classification/bridge and inside-pi pipeline reconstruction.
- `hive-ipc` is the daemon <-> client contract: wire records (`hello`, request/response), method
  and event name tables, error codes, `seq` helpers and protocol version checking. It depends
  only on serde/thiserror.
- `hive-mod-api` defines the embeddable module contract (`Module`, `Item`, `ActionSpec`,
  `FieldSpec`, `SideEffect`, `Health`, `Registry`, idempotency keys). `hive-mod-demo` implements
  the demo module against that contract.
- `hive-daemon` is the `hived` binary plus library: tokio actor over the unix socket, pi
  supervisor, event bus with `seq`, notifications/status file, source module host/cache/action
  queue, subscription status, orchestration task and shell-independent service lifecycle.
- `hive-cli` is the `hive-cli` binary: shell-level lifecycle (`up`, `down`), `status [--json]`,
  `projects`, `sessions`, `send`, `focus`, `events`, and `doctor [--json]` diagnostics
  (read-only database inspection, config/paths/socket/pi/subs/modules/trackers checks).
- `hive-ui` is the library crate behind the GUI binary `hive`: pure view models (`projects`,
  `sessions`, `chat`, `history`, `modules`, `subs`, `pipeline`, `terminal`, `prompt_dialog`,
  `action_dialog`), Iced views under `views/`, theme, i18n constants, headless test helpers, and
  the daemon/local client. The GUI binary is named `hive`, not `hive-ui`.
- `hive-term` isolates the shell terminal backend from the UI: a Linux PTY pane on
  `libc::forkpty`, producing plain-text screen output (see ADR 0010).
- `hive-testkit` provides the `fake-pi` binary, scenario/fixture helpers and `SandboxEnv` for
  isolated tests; only test targets use it.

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

## 3. pi RPC integration

- Spawning: one `pi --mode rpc` process per agent session, with `cwd` set to the project
  directory, `--session-id <hive-session-uuid>`, optional `--name`, `--model`, `--provider`,
  `--thinking`, `--preset` and `--session-dir`; resume uses `--session <path>` instead of a new
  session id. `--name` is synchronised back through `set_session_name`; resume restores the model
  from `get_state`.
- Transport: JSONL over stdin/stdout split only on `\n`, tolerating CRLF and partial reads
  (UTF-8 validated on complete lines). Commands are correlated to responses by `id`;
  unsolicited records are events. Provider/process errors become typed errors and stderr keeps a
  50-line tail for session error details.
- Whitelisted v1 commands (`hive-pi::command`): `prompt`, `steer`, `follow_up`, `abort`,
  `get_state`, `get_messages`, `get_session_stats`, `set_model`, `get_available_models`,
  `set_thinking_level`, `set_session_name`, `new_session`. Forbidden commands (`bash`,
  `compact`, `fork`, `clone`, `switch_session`, `export_html`, `bash_abort`,
  `set_auto_compaction`, `set_auto_retry`, `get_tree`, `get_entries`, `get_commands`) are not
  exposed.
- Events and state: `state_transition` maps pi events onto `SessionState`. `agent_start` ->
  `running`; `agent_settled` is the terminal event (`done`, or `stopped` if aborted, preserving
  `error`); `message_end` with `stopReason: "error"` -> `error` (provider quota/balance/network
  reasons are classified, quota errors recorded for the subscription badge); compaction events
  -> `compacting` -> `running`; `agent_end`, retries and streaming deltas do not change the
  status. `message_end.message` is the authoritative message text; `text_end`/`thinking_end`/
  `toolcall_end` settle streamed replacements; `tool_execution_*` feeds tool cards; `queue_update`
  feeds the steer/follow-up counter.
- Extension UI: blocking requests `select`, `confirm`, `input`, `editor` enter a FIFO dialog
  queue per session and move the session to `waiting_user`; request `timeout` is honoured
  (expiry sends `cancelled: true`). Fire-and-forget methods `notify`, `setStatus`, `setTitle`,
  `set_editor_text` are displayed without a response. Policy `auto-trust-safe` auto-acknowledges
  only trusted fire-and-forget methods (`notify`, `setStatus`, `setTitle`), never blocking
  dialogs. Extension UI content is not logged at `info`.
- Inside-pi pipelines: `hive-pi::pipeline_inside` reconstructs a stepper from `subagent` tool
  calls and extracts the reviewer verdict (`VERDICT: APPROVE` / `VERDICT: REQUEST_CHANGES`, last
  line wins) from assistant text (`message_end`).

## 4. Data model, configuration and paths

- Configuration: `~/.config/hive/config.toml` (overridable via `HIVE_CONFIG_DIR`). Sections:
  `[general]` (`project_roots`, `max_concurrent_sessions`, `default_model`, `default_thinking`,
  `ui_policy`), `[pi]` (`binary`, `agent_dir`, `extra_args`), `[notifications]` (`enabled`,
  `only_when_unfocused`, `on`), `[bar]` (`status_file`), `[modules]` (`enabled`, per-module
  tables such as `[modules.demo]`), `[pipelines]` (`default_mode`, `max_fix_rounds`,
  `max_parallel_coders`). Config validation rejects secret-like keys (token/password/secret/key
  with a value); credentials stay in external files and only their paths are known.
- Files: database `~/.local/share/hive/hive.db` (WAL, plus `-wal`/`-shm`), logs
  `~/.local/share/hive/logs/hived.log` (10 MB × 5 rotation), socket
  `$XDG_RUNTIME_DIR/hive/hived.sock`, bar snapshot `~/.local/state/hive/status.json`, focus
  contract `~/.local/state/hive/focus.json` (with legacy `focus` session-id file as fallback),
  and pi's own session files under `~/.pi/agent/sessions/` (never written by hive).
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
  session files degrade to a visible marker while the chat still opens.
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
  starts in FIFO order (no queue jumping). Prompt and resume of an inactive session at the limit
  are refused with a readable `invalid_request` without changing state; resuming a queued session
  removes it from the queue. Duplicate submits for an active or queued id do not double-count.
- Role/subscription routing (`Planner`, `Coder`, `Reviewer`) is **metadata only** in v1: Planner
  and Reviewer prefer the active subscription, coders spread between active and fallback by a
  threshold, and a manual `sessions.create` `subscription` override wins when that subscription is
  available. The daemon records the choice and never switches models automatically (spec §10);
  unknown subscription metadata is treated as available so sessions are not blocked.

## 6. Pipelines

Two modes exist:

1. **Inside pi** (`[pipelines].default_mode = "inside"`): the planner preset (`planner` or
   `planner-zai`) runs inside the pi session; hive observes `subagent` tool calls to render a
   stepper and parses the reviewer verdict from assistant messages. No extra processes are
   orchestrated by hive.
2. **Hive orchestration** (`default_mode = "hive"`): `hive-daemon::orchestrator_task` and
   `hive-core::orchestrator` implement a state machine `plan -> parallel coders -> reviewer ->
   fix rounds`. The planner output is parsed with the numbered-task contract (`1. Title`,
   `2) Title` with indented bodies) and fallbacks (markdown headings, then bullets). Each task
   gets a coder session; coders run in parallel up to `max_parallel_coders`; the reviewer can
   return `VERDICT: APPROVE` or `VERDICT: REQUEST_CHANGES`. On `REQUEST_CHANGES`, fix rounds up
   to `max_fix_rounds` (default 2) reuse the same coder session ids. A failed coder is recorded
   in the report (`ok: false`) without aborting the run; exceeding fix rounds finishes with a
   report and `Failed`. `run_orchestration` is the fake-pi integration seam; v1 has no dedicated
   GUI trigger for orchestration (the session stepper still renders inside-pi runs).

## 7. Source modules

- Kernel code never branches on a concrete tracker id. External sources implement the
  `hive-mod-api::Module` contract (`id`, `version`, `display_name`, `capabilities`, `fetch`,
  `describe`, `actions`, `perform`, `configure`, `health`) and are registered in a `Registry`;
  v1 statically registers only `hive-mod-demo`, and `[modules] enabled` selects active modules.
  Nexus/Trello modules are planned for v1.1.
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

## 8. Terminal pane

`hive-term` implements the shell tab as a Linux PTY pane using `libc::forkpty`: the shell becomes
a session leader with its own controlling terminal (environment and absolute shell path prepared
in the parent before forking; only chdir/execve/_exit in the child), resize updates the PTY
window size, and dropping/closing a pane kills and reaps the whole process group. Screen output is
plain text with bounded buffers (64 KiB), not a full cursor-addressing terminal emulator; this
deviates from the original `iced_term` plan line and is recorded in ADR 0010. The GUI `Terminal`
page owns tab state independently from agent sessions and the daemon.

## 9. Notifications, focus and bar

- Notifications fire on configured transitions (`waiting_user`, `done`, `error`) with a 30 s
  per-`(session_id, state)` dedup window. `done` is only emitted for sessions launched from the
  UI; orchestral steps aggregate to one notification per run. Suppression applies only when the
  window reports focused **and** the session is the active tab.
- Focus is file-based: the GUI atomically writes `state_dir/focus.json` (`focused` and active
  session id); the daemon reads it before each state transition and accepts the legacy
  `state_dir/focus` file as fallback.
- `status.json` feeds the Omarchy QML bar widget (`contrib/omarchy/plugins/klomanton.hive/`),
  which polls every 2 s, shows running/waiting/error counts, hides itself when the snapshot is
  missing or older than 10 s, sanitises all strings and session ids before display, and focuses a
  session via `hive-cli focus <session_id>` on click. The QML defaults its status path to
  `$XDG_STATE_HOME/hive/status.json` (falling back to `$HOME/.local/state/hive/status.json`) and
  can be pointed at another file via its `statusFile` property. Before invoking the CLI the QML
  allows only session ids matching `/^[A-Za-z0-9._-]+$/`; `hive-cli focus` itself validates that
  the session exists via `sessions.list` before writing the focus file.

## 10. Degradation rules

- pi not found: GUI shows a banner/instruction; sessions are not created; projects and history
  remain usable.
- Missing `~/.pi/agent/auth.json`: session still starts; the first provider error is shown as-is.
- Module init failure: module marked unavailable; daemon and sessions unaffected.
- Module hang/crash: 3 s timeout/panic recovery; only that source tab shows `Error` with
  `last_error`, cached items remain if present.
- Network/provider failure: provider errors shown with reason; quota errors badge the active
  subscription; trackers serve the cached snapshot; retry is a new `prompt`.
- Occupied socket / another daemon: client connects to the existing daemon; wrong protocol
  version gives a readable error and exits.
- SQLite busy: retries with backoff up to 2 s, then a readable error without losing sessions.
- Disk full: session marked `error` with the cause; event recording degrades to memory where
  possible.
- Deleted pi session file: chat opens empty with a "history unavailable" marker; a new pi file is
  created on the next prompt.
- Terminal spawn failure: the tab is created with `pane: None` and shows the error instead of
  crashing the UI.

## 11. Test architecture

- `hive-testkit` provides `fake-pi`, a scenario-driven implementation of the pi RPC subset
  (normal run, question/extension UI, quota error, long stream, crash) selected with
  `--scenario <path>`, plus fixture files and `SandboxEnv`. `SandboxEnv` sets `HIVE_CONFIG_DIR`,
  `HIVE_DATA_DIR`, `HIVE_STATE_DIR`, `HIVE_RUNTIME_DIR`, `HOME` and XDG variables to a temporary
  directory and serializes environment mutation, so daemon/CLI/UI tests never touch real user
  state.
- Layers:
  - unit/contract tests in `hive-core`, `hive-ipc`, `hive-mod-api`, `hive-mod-demo`,
    `hive-testkit`;
  - store tests in `hive-store` (idempotent migrations, CRUD, busy retry, upgrade v1→v2);
  - pi transport/protocol tests in `hive-pi` against fake-pi (framing, partial lines, CRLF,
    correlation, state machine, UI bridge, pipeline parsing, resume);
  - daemon e2e over a real unix socket with fake-pi in `hive-daemon` (lifecycle, events, seq
    resync, shutdown child cleanup, notifications/focus, subs, modules, orchestration,
    concurrency queue);
  - CLI and packaging/release contract tests in `hive-cli`;
  - UI view-model tests and **headless Iced** tests in `hive-ui`: view elements are materialized
    with `iced::advanced::widget::Tree::new` (tiny-skia + Wayland features, no window, GPU or
    compositor) to assert the real widget tree and node counts;
  - shell PTY tests in `hive-term` (`echo $PWD`, output ordering, resize, close/drop process
    cleanup).
- `scripts/test-foundation.sh` is the CI gate (`cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`). The CI
  workflow runs the same checks and an explicit `cargo build --workspace --release`.
  `scripts/test-spec.sh` reports passed=0 failed=0 for every task in v1.0 (no
  `#[ignore = "blocked by Tn"]` skeletons remain) and always exits 0.
