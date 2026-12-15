# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and Nexus/Trello tasks with
confirmed writes.

**Status: pre-alpha.** M0, M1, M2 and M3 are implemented: the Rust workspace, the SQLite store, the
pi RPC client, the IPC protocol (`hive-ipc`), the `hived` daemon (unix socket, pi supervisor, event
stream with `seq`, graceful shutdown), the `hive-cli` client (`up`, `down`, `status`, `projects`,
`sessions`, `send`, `focus`, `events`) and the `hive` GUI binary on top of `hived`/`hive-cli`. The
GUI binary is `hive` (its crate is `hive-ui`, which holds the view models; the binary is not named
`hive-ui`), and the daemon binary is `hived`.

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

The v1 test suite for the remaining tasks (M4–M6 and T72–T74) still exists as red specification
skeletons (`#[ignore = "blocked by Tn"]`); next is M4 (modules).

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
  hive-daemon/    hived binary: unix socket, pi supervisor, event stream, modules/notify
  hive-cli/       hive-cli binary: scripts, bar widget, diagnostics
  hive-mod-api/   embeddable module contract (Module, Item, ActionSpec, registry)
  hive-mod-demo/  demo module for v1 (fixtures, dry-run, rate limit)
  hive-ui/        GUI binary hive + view models (Iced 0.14)
  hive-term/      terminal wrapper (iced_term/PTY, T21)
  hive-testkit/   fake-pi and shared fixtures
scripts/          test and soak helpers
```

License: MIT.
