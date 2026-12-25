# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and Nexus/Trello tasks with
confirmed writes.

**Status: pre-alpha.** M0, M1, M2, M3, M4 and M5 are implemented: the Rust workspace, the SQLite
store, the pi RPC client, the IPC protocol (`hive-ipc`), the `hived` daemon (unix socket, pi
supervisor, event stream with `seq`, graceful shutdown, source modules, orchestration, concurrency
limit and queue), the `hive-cli` client (`up`, `down`, `status`, `projects`, `sessions`, `send`,
`focus`, `events`) and the `hive` GUI binary on top of `hived`/`hive-cli` (projects, chat,
history, subscriptions, source modules, pipeline stepper). The GUI binary is `hive` (its crate is
`hive-ui`, which holds the view models; the binary is not named `hive-ui`), and the daemon binary
is `hived`.

The M2 GUI (Iced 0.14) provides:

- project panel with add/remove, missing-directory marker and a per-project session tree, plus a
  Ctrl+P project palette with filter and keyboard selection;
- session tabs with status badges and counts, a New session button (Ctrl+N), and close
  confirmation for live pi states (`Starting`, `Waiting user`, `Running`, `Compacting`);
- native markdown chat with tool cards, chronological timeline ordering, streaming text that
  settles on `text_end` / `agent_settled` / session-state transitions, steer/follow-up queue,
  model and thinking-level pickers, and a Stop action while a run is active;
- empty states for no projects and no sessions, and a pi-missing banner when the configured
  binary cannot be found;
- history page with search and project/state filters, resume of closed sessions with restored
  messages (also when opening an existing daemon session), and a one-line marker when the pi
  session file is missing (the tab still opens with an empty chat);
- one-line status area with expandable error details (`Details`), link clicks restricted to
  `http`/`https` and opened via `xdg-open`, and a cached light/dark theme toggle that follows the
  current Omarchy palette;
- daemon event subscription with seq-gap resync (`state.snapshot` + resubscribe from the snapshot
  `seq`, no duplicate messages), throttled reconnects, and a local-mode fallback status line when
  `hived` is not running.

The M3 additions provide:

- prompt dialogs for blocking extension UI requests (`confirm`, `select`, `input`, `editor`) in a
  FIFO queue, with client-side and daemon-side timeout expiry (`cancelled`), and the
  `auto-trust-safe` policy that auto-acknowledges only fire-and-forget `notify`, `setStatus` and
  `setTitle`;
- fire-and-forget extension UI requests (`notify`, `setStatus`, `setTitle`, `set_editor_text`) are
  displayed without sending a response: a one-line status notice, a per-session status marker on
  the tab/sidebar, a session tab and pane title update, and a composer prefill for the active
  session;
- desktop notifications on configurable session state changes with a 30 s per-session/state
  dedup window, focus suppression for the focused active session, per-run aggregation of
  orchestration `done` events, and the `notify.test` IPC method; the focus contract is file-based:
  the GUI atomically writes `state_dir/focus.json` (`focused` + active session), the daemon reads
  it before each state transition, and the legacy `state_dir/focus` session-id file is accepted
  as a fallback;
- an atomic, throttled `status.json` snapshot (daemon info, counts, sessions, subscriptions) for
  the bar widget;
- a subscriptions page showing active/fallback subscriptions, `checked_at` and per-provider
  readiness badges, with a red active badge on a recent quota error or non-ready active
  provider; provider auth checks run `pi auth check` throttled to 60 s per provider. Opening the
  page uses cached readiness (`refresh: false`) on a background thread, and the explicit Refresh
  action triggers forced checks in the background with a Refreshing indicator, so the GUI never
  blocks on auth checks.

The M4 additions provide the source-module system (v1):

- the `hive-mod-api` contract (`Module`, `Item`, `ActionSpec`, `FieldSpec`, `SideEffect`, `Health`)
  and a built-in module registry in the daemon, configured with `[modules] enabled` (default
  `demo`) and per-module `[modules.<id>]` sections;
- an isolated `ModuleHost`: every module call runs off the daemon task with a hard 3 s timeout and
  panic recovery, so a failing, hanging or panicking module only marks its own tab as `Error`,
  records `last_error` and publishes a `modules.state` event while sessions and other modules keep
  working;
- a `module_items` SQLite cache with a 60 s TTL; fresh items are served from the cache, expired
  entries are refreshed, filters are applied on read, and a failed refresh falls back to the stale
  snapshot with a readable error;
- `modules.list`, `modules.items`, `modules.item`, `modules.act` and `modules.configure` IPC
  methods, plus `modules.state` and `modules.items_updated` events;
- the demo module (`hive-mod-demo`): 20 fixture items (including `demo-error` for intentional
  degradation), three write actions (`status.in_progress`, `status.review`, `comment`) with
  dry-run support, per-action rate limit 5/min and daily idempotency;
- the action confirmation flow: an `ActionDialog` built from `ActionSpec` (text, duration and
  select fields), a dry-run payload preview, explicit confirmation, cancel that never mutates, and
  a sequential `ActionQueue` with rate-limit pausing and writes audited in `module_actions` with
  unique idempotency keys;
- the universal source-module tab in the GUI: one tab per module with independent
  loading/error/disabled states, grouping by subtitle preserving item order, state/query/label
  filters, item details with action buttons, and a Run agent action that creates a session with
  the item context in its prompt.

The M5 additions provide pipelines and concurrency:

- pipeline inside pi: planner presets (`planner`, `planner-zai`), a stepper reconstructed from
  `subagent` tool calls, reviewer verdict parsing (`VERDICT: APPROVE` /
  `VERDICT: REQUEST_CHANGES`, the last verdict line wins) and verdict highlighting; the GUI
  session pane renders the stepper and the verdict banner above the chat when a run has steps or a
  verdict;
- hive-side orchestration: a numbered-plan contract (`1. Title`, `2) Title`) with indented bodies
  and fallback parsing (markdown headings, then bullets), a state machine
  plan -> parallel coders -> reviewer -> fix rounds up to `max_fix_rounds` (default 2) reusing the
  same coder session ids, a failed coder recorded without aborting the run, and the
  `run_orchestration` fake-pi integration seam in
  `crates/hive-daemon/src/orchestrator_task.rs`;
- concurrency and subscriptions: `Scheduler` enforces `general.max_concurrent_sessions` (default
  3) with a FIFO queue of `queued` sessions that start when a slot frees (terminal state, abort or
  close), and prompt/resume of an inactive session are refused with a readable error when the
  limit is full; role/subscription routing (`Planner`/`Reviewer` prefer active, coders spread
  active/fallback by the documented threshold, manual `subscription` override) is routing metadata
  only in v1 (no automatic model switch, spec §10); `state.snapshot` includes `counts` with
  `queued`; `sessions.create` accepts an optional `subscription: "active"|"fallback"`.

M5 (T18–T20) is implemented and all of its skeleton tests were promoted to the green suite; the
remaining red specification skeletons (`#[ignore = "blocked by Tn"]`) are M6 (T21 shell tab, T22
bar widget, T23 packaging, T24 release); next is M6.

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/roadmap.md](docs/roadmap.md) — beyond v1

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # green foundation tests; ignored skeletons are skipped
scripts/test-foundation.sh          # fmt + clippy + green tests, as in CI
scripts/test-spec.sh                # red specification skeletons, per-task summary; always exits 0
cargo test --workspace -- --ignored # same skeletons directly (expected to fail while tasks are open)
```

Expected test counts change as tasks are implemented and skeletons are promoted to the green suite;
see [docs/testing.md](docs/testing.md) for the test layers, task → tests map and conventions.

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths
  hive-store/     SQLite schema, migrations, repositories, busy retry
  hive-pi/        pi RPC client: spawn, JSONL transport, commands/events, state mapping
  hive-ipc/       daemon <-> client protocol (JSONL, methods, events, seq)
  hive-daemon/    hived binary: unix socket, pi supervisor, event stream, modules/notify, orchestration/scheduler
  hive-cli/       hive-cli binary: scripts, bar widget, diagnostics
  hive-mod-api/   embeddable module contract (Module, Item, ActionSpec, registry)
  hive-mod-demo/  demo module for v1 (fixtures, dry-run, rate limit)
  hive-ui/        GUI binary hive + view models (Iced 0.14)
  hive-term/      terminal wrapper (iced_term/PTY, T21)
  hive-testkit/   fake-pi and shared fixtures
scripts/          test and soak helpers
```

License: MIT.
