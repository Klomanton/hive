# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and confirmed writes to
source modules (the demo module ships in v1.0; Nexus/Trello modules are planned for v1.1).

**Status: v1.0 complete and released (version 0.1.0).** M0–M6 (T1–T24 and T72–T74) are implemented: the Rust
workspace, the SQLite store, the pi RPC client, the IPC protocol (`hive-ipc`), the `hived` daemon
(unix socket, pi supervisor, event stream with `seq`, graceful shutdown, source modules,
orchestration, concurrency limit and queue), the `hive-cli` client (`up`, `down`, `status`,
`projects`, `sessions`, `send`, `focus`, `events`), the `hive` GUI binary on top of
`hived`/`hive-cli` (projects, chat, history, subscriptions, source modules, pipeline stepper),
the shell tab (`hive-term`), the Omarchy bar widget, packaging (`contrib/`), documentation and
release metadata. The GUI binary is `hive` (its crate is `hive-ui`, which holds the view models;
the binary is not named `hive-ui`), and the daemon binary is `hived`.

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
  the bar widget, refreshed with a 5 s heartbeat so the widget can distinguish a live daemon from a
  stale snapshot;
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

The M6 additions provide the terminal tab, bar widget and packaging:

- shell tab: `hive-term` implements a Linux PTY pane on `libc::forkpty` (the shell is a session
  leader with its own controlling terminal; closing/dropping the pane kills the whole process
  group), and the GUI `Terminal` page opens shell tabs in a project directory, independent of
  agent sessions and the daemon. The terminal backend is deliberately a minimal PTY wrapper with
  plain-text screen output, not a full terminal emulator (see
  [docs/adr/0010-terminal-backend-forkpty.md](docs/adr/0010-terminal-backend-forkpty.md));
- Omarchy bar widget in `contrib/omarchy/plugins/klomanton.hive/`: reads `status.json`, shows
  running/waiting/error counts, hides itself when the daemon is absent or the snapshot is stale,
  and clicks focus the most relevant session through `hive-cli focus <session_id>`;
- packaging in `contrib/`: `PKGBUILD` (Arch package installing `hive`, `hived`, `hive-cli`, the
  systemd user unit, desktop entry and icon), `systemd/hived.service` (user unit, no root, only
  the unix socket), `hive.desktop` and `hive.svg`;
- release deliverables: this README, `docs/architecture.md`, `docs/adr/`, `CHANGELOG.md` and the
  CI workflow covering formatting, clippy, tests and release build.

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/architecture.md](docs/architecture.md) — crate map, process/IPC model, data model and concurrency
- [docs/adr/](docs/adr/) — architecture decision records (ADR 0001–0013)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/testing.md](docs/testing.md) — test layers, task → tests map and conventions
- [docs/roadmap.md](docs/roadmap.md) — beyond v1
- [CHANGELOG.md](CHANGELOG.md) — release notes

## Installation

Requirements:

- Linux with Wayland (X11 and other platforms are not supported);
- a stable Rust toolchain via [rust-toolchain.toml](rust-toolchain.toml) (includes `rustfmt` and
  `clippy` for checks);
- `pi` available in `PATH` with its agent directory at `~/.pi/agent` (pi ≥ the version documented in
  the pi RPC docs; the daemon spawns `pi --mode rpc`);
- optional: [Omarchy](https://omarchy.org/) for the bar widget (`omarchy bar put`) — the GUI works
  without it.

### Build from source

```bash
cargo build --release
```

This produces the three release binaries in `target/release/`: `hive` (the GUI), `hived` (the
daemon) and `hive-cli` (scripts, bar-widget focus and diagnostics). Because the workspace also
contains `hive-testkit`, the same build produces the `fake-pi` testkit binary used by the test
suite (it is not needed at runtime). Install the three release binaries into `/usr/bin` (or another
directory in `PATH`), install the desktop entry/icon/systemd unit, then enable the daemon:

```bash
sudo install -Dm755 target/release/hive /usr/bin/hive
sudo install -Dm755 target/release/hived /usr/bin/hived
sudo install -Dm755 target/release/hive-cli /usr/bin/hive-cli
sudo install -Dm644 contrib/hive.desktop /usr/share/applications/hive.desktop
sudo install -Dm644 contrib/hive.svg /usr/share/icons/hicolor/scalable/apps/hive.svg
sudo install -Dm644 contrib/systemd/hived.service /usr/lib/systemd/user/hived.service
systemctl --user enable --now hived
```

The daemon is a per-user service: it owns the SQLite store in `~/.local/share/hive/`, the pi
processes and the unix socket in `$XDG_RUNTIME_DIR/hive/hived.sock`; it opens no network listeners
and needs no root.

### Arch package

`contrib/PKGBUILD` builds the release binaries from the repository checkout and installs the
binaries, the systemd user unit, the desktop entry and the icon:

```bash
cd contrib
makepkg -f
sudo pacman -U hive-0.1.0-1-x86_64.pkg.tar.zst
```

(The package version follows `pkgver` in `PKGBUILD`.)

### Bar widget (Omarchy)

Copy the QML plugin into the Omarchy user plugin directory and put it on the bar:

```bash
cp -r contrib/omarchy/plugins/klomanton.hive ~/.config/omarchy/plugins/ \
  && omarchy bar put klomanton.hive --section right
```

### Smoke check

With `hived` running, run the post-install smoke check:

```bash
hive-cli doctor
hive-cli doctor --json
hive-cli status
hive-cli status --json
```

`hive-cli doctor` is a read-only diagnostic pass over `version`, `paths`, `config`, `socket`,
`database`, `pi`, `subs`, `modules` and `trackers`; it prints `[ok|warn|fail] <name>: <detail>`
lines plus a summary, exits non-zero only when a check fails, and `--json` emits
`{ok, checks: [{name, status, detail}], summary: {ok, warn, fail}}`. `hive-cli status --json`
prints the daemon version, protocol version, socket path, session counts and project count.
Launch `hive` from the app launcher or run `hive` directly.

## Known limitations

v1.0 deliberately ships a focused scope (see spec §1.2/§18 and `docs/plan-v1.1.md`):

- **Subscriptions are display-only.** There is no automatic subscription switching in v1; changing
  the model is manual per session (or by changing the default). Role/subscription routing is
  routing metadata only, and the daemon never substitutes a model behind the user's back.
- **Attachments and images are not displayed in chat.** Messages render as text/markdown; image
  and file attachment content is not shown.
- **No worktree or git branch support in v1.** Agents work in the project's current working
  directory; per-task worktrees are planned for v1.1.
- **Nexus and Trello modules are not shipped in v1.0** (planned for v1.1). Only the demo module
  (`hive-mod-demo`) ships and is enabled by default.
- **No in-app diff review, commit or push.** Use the shell tab or your own git tooling.
- **No full-text search across history and no export.** History search covers the session list;
  session text remains in pi's session files.
- **No themes beyond the Omarchy light/dark palette and no i18n beyond English** (Russian is
  planned for v1.7).
- **Linux/Wayland only, single user, no remote machines.** No macOS/Windows build; agents run on
  this machine only (remote projects are usable through `ssh` in the shell tab).
- **Hive-side orchestration has no dedicated GUI trigger in v1.** The pipeline stepper and
  verdict banner work for sessions running the planner preset; `run_orchestration` is the daemon
  seam for orchestration and is exercised through fake-pi tests.
- **The shell tab terminal backend is a minimal PTY** (`libc::forkpty` with plain-text screen
  output), not a full terminal emulator; shell applications that need cursor addressing or
  advanced terminal features may render imperfectly.

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # green test suite
scripts/test-foundation.sh          # fmt + clippy + tests, as in CI
scripts/test-spec.sh                # per-task ignored-skeleton summary: 0/0 for all tasks
cargo test --workspace -- --ignored # same check directly (no ignored tests in v1.0)
```

Standalone acceptance/debug scripts (see [docs/testing.md](docs/testing.md) for details):

- `scripts/soak.sh [--fast|--seconds N|--sessions N|--scenario NAME]` — private `hived` +
  fake-pi soak (default 2 hours / 8 sessions, `--fast` = 300 s acceptance run, RSS ≤ 300 MB).
- `scripts/install-check.sh` — build the Arch package, stage it in a temp root, check layout and
  run the staged daemon through `hive-cli up`/`doctor`/`status`/`down` in a hermetic sandbox.
- `scripts/demo-scenario.sh [--skip-cargo-tests]` — headless demo of the spec §17.1 phases with
  fake-pi (install sanity/doctor, sessions, agent question, stop/resume, demo module, pipeline,
  shell tab, bar status/focus, shutdown).

v1.0 has no ignored test skeletons; see [docs/testing.md](docs/testing.md) for the test layers,
task → tests map and conventions.

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths, scheduling, orchestrator state machine, subs
  hive-store/     SQLite schema, migrations, repositories, busy retry
  hive-pi/        pi RPC client: spawn, JSONL transport, commands/events, state mapping, pipelines
  hive-ipc/       daemon <-> client protocol (JSONL, methods, events, seq)
  hive-daemon/    hived binary: unix socket, pi supervisor, event stream, modules/notify, orchestration/scheduler
  hive-cli/       hive-cli binary: scripts, bar widget focus, diagnostics
  hive-mod-api/   embeddable module contract (Module, Item, ActionSpec, registry)
  hive-mod-demo/  demo module for v1 (fixtures, dry-run, rate limit)
  hive-ui/        GUI binary hive + view models (Iced 0.14)
  hive-term/      shell terminal pane (libc::forkpty PTY, plain-text screen, T21)
  hive-testkit/   fake-pi and shared fixtures
contrib/          PKGBUILD, systemd user unit, desktop entry/icon, Omarchy bar widget
docs/             spec, plan, architecture, ADRs, testing, roadmap
scripts/          test and soak helpers
```

License: MIT.
