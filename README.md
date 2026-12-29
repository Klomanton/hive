# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and confirmed writes to
source modules (the demo module ships in v1.0; Nexus/Trello modules are planned for v1.1).

**Status: v1.0 complete and released (version 0.4.5), console-only sessions.** M0–M6 (T1–T24 and
T72–T74) are implemented: the Rust workspace, the SQLite store, the console PTY backend
(`hive-term`), the IPC protocol (`hive-ipc`), the `hived` daemon (unix socket, console session
supervisor, event stream with `seq`, graceful shutdown, source modules, concurrency limit and
queue), the `hive-cli` client (`up`, `down`, `status`, `projects`, `sessions`, `send`, `focus`,
`events`), the `hive` GUI binary on top of `hived`/`hive-cli` (projects, console session tabs,
history, subscriptions, source modules), the shell tab (`hive-term`), the Omarchy bar widget,
packaging (`contrib/`), documentation and release metadata. The GUI binary is `hive` (its crate
is `hive-ui`, which holds the view models; the binary is not named `hive-ui`), and the daemon
binary is `hived`.

**Agent sessions are console-only.** Each session is an interactive `pi` TUI running in a PTY
owned by `hived`; the GUI attaches through `sessions.terminal`, renders the terminal on a `vt100`
canvas in the Orca terminal palette (background `#101116`, foreground `#00a2ff`, cursor `#9dff00`,
independent of the app light/dark theme), streams input via `sessions.input`, resizes with
`sessions.resize`, and receives live output as ephemeral `session.output` events. Live session
statuses follow pi's OSC 7501 program status reports (`working` → `running`, `idle`,
`blocked`/`done`/`error` → `waiting_user`), ending in `stopped` or `error` when the process
exits. Model, thinking level and preset come from config (`[general] default_model`,
`default_thinking`, `default_preset`) and `pi.extra_args`; change them inside pi's own TUI if
needed. The earlier RPC/native chat mode was removed: `pi --mode rpc`, the native markdown
chat/timeline, prompt dialogs and `ui_response`, the pipeline stepper/verdict, model/thinking
pickers and hive-side orchestration no longer exist.

The M2 GUI (Iced 0.14) provides:

- project panel with add/remove, missing-directory marker and a per-project session tree, plus a
  Ctrl+P project palette with filter and keyboard selection;
- session tabs with status badges and counts, a New session button (Ctrl+N), and close
  confirmation for live pi states (`Starting`, `Idle`, `Waiting user`, `Running`,
  `Compacting`);
- console session tabs that attach to the session PTY replay ring and render the live `pi` TUI
  (`vt100` screen, ANSI/256/24-bit palettes, bold/italic/underline/inverse, cursor) on the Orca
  terminal profile; keyboard input is encoded and forwarded to the PTY (Enter submits, while
  Ctrl+Enter / Shift+Enter insert a newline) and window resizes update
  the terminal grid; close uses `kill_process: true`;
- console controls: 2000 lines of scrollback, scrolled with the mouse wheel over the console or
  with `Shift+PageUp` / `Shift+PageDown` (`Shift+Home` / `Shift+End` jump to the oldest line /
  back to the live screen). While history is being viewed the cursor is hidden and incoming
  output keeps the viewed lines in place; any console input, a re-attach or a resize returns to
  the live screen, and scrolling is off in the alternate screen. `Ctrl+V` / `Ctrl+Shift+V`
  pastes the Wayland clipboard: plain text goes into the PTY (bracketed paste when the
  application enabled it), and a clipboard image (any `image/*`, PNG preferred: png,jpg,webp,gif,
  bmp,tiff) is saved to a private `0600` file
  `/tmp/hive-paste-<date>-<time>-<pid>.{png,jpg,webp,gif,bmp,tiff}` whose path (plus a space) is
  inserted into the console, so pi receives it as a file path; on the Terminal page an image
  appends its path (space-separated from existing input) to the input field. An empty clipboard
  does nothing, and clipboard errors (missing `wl-paste`, timeout) appear in the status line;
- empty states for no projects and no sessions, and a pi-missing banner when the configured
  binary cannot be found;
- history page with search and project/state filters and resume of closed sessions (resuming
  reattaches the console, which continues pi's session file when present);
- automatic session titles: when a session starts with an auto placeholder title (`Session N` /
  `Сессия N`, or no title), the daemon watches pi's session JSONL file for the first user message
  and asks a one-shot `pi --print` call (no tools, extensions, skills, MCP, context files or
  thinking; model `[general] default_model`, 30 s timeout) for a short 3–8 word title in the
  message's language, falling back to the first line of the message when the call fails; custom
  titles (a module item title, `sessions.rename`) are never replaced, and the new title arrives as
  `sessions.updated` so the open tab, the session header and an open History page update live
  ([ADR 0019](docs/adr/0019-session-title-generation.md));
- Settings window from the topbar Settings button: interface language (English/Русский), Theme
  (Calm / Orca Neon), default model and default preset, selected from searchable dropdowns, plus
  Concurrent sessions (the `[general] max_concurrent_sessions` limit, default 3) as a numeric
  field; saved to `~/.config/hive/config.toml`. All settings — language, theme, default model,
  default preset and the concurrency limit — apply immediately: the GUI sends the limit to the
  running daemon via `settings.apply`, raising it starts queued sessions at once, and lowering it
  keeps running sessions and queues new ones;
- 28 px bottom status bar with shortcut key chips (Ctrl+K, Ctrl+N, Ctrl+P) and the
  daemon/local-mode indicator, plus one-line status areas with expandable error details
  (`Details`) on History and Sources; light/dark is toggled by the icon button in the topbar next
  to Settings for the active built-in theme preset (Calm / Orca Neon), and custom `colors.toml`
  theme files are not loaded; the console keeps its own terminal colors;
- daemon event subscription with seq-gap resync (`state.snapshot` + resubscribe from the snapshot
  `seq`, no duplicate messages), throttled reconnects, and a local-mode fallback status line when
  `hived` is not running.

The GUI redesign (U1–U4) uses the calm graphite theme with a single Orca accent:

- 46 px topbar with the brand mark, section tabs on the workspace page (Sessions, History,
  Sources, Subscriptions, Terminal), page title/back/refresh actions on other pages, and
  theme/settings icon buttons;
- searchable 280 px sidebar with project groups, session rows and status dots, plus a 28 px
  status bar with shortcut key chips and the daemon indicator;
- 50 px session header (title, status pill, model/preset meta) and a collapsible 312 px right-hand
  session context panel that auto-hides below 1100 px;
- Ctrl+K command palette for actions, projects and open sessions, Ctrl+/ keyboard shortcuts overlay
  and the Ctrl+P project palette;
- empty states with primary actions on the Workspace, History, Sources, Terminal and Subscriptions
  pages;
- Settings → Theme switches between Calm (calm graphite + Orca accent, default) and Orca Neon
  (black-violet surfaces with neon accents), stored as `theme_preset = "calm" | "neon"` in
  `[general]` and applied immediately on save.

The M3 additions provide:

- desktop notifications on configurable session state changes with a 30 s per-session/state
  dedup window, focus suppression for the focused active session, and the `notify.test` IPC
  method; the focus contract is file-based:
  the GUI atomically writes `state_dir/focus.json` (`focused` + active session), the daemon reads
  it before each state transition, and the legacy `state_dir/focus` session-id file is accepted
  as a fallback;
- an atomic, throttled `status.json` snapshot (daemon info, counts, sessions, subscriptions) for
  the bar widget, refreshed with a 5 s heartbeat so the widget can distinguish a live daemon from a
  stale snapshot;
- a subscriptions page showing active/fallback subscriptions, `checked_at` and per-provider
  readiness badges, with a red active badge on a recent quota error or non-ready active
  provider; quota-error badges only appear when the 24 h quota log has entries, and console mode
  does not parse provider output, so the quota log is normally empty. Provider auth checks run
  `pi auth check` throttled to 60 s per provider. Opening the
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
- external module processes (v1.1, [ADR 0017](docs/adr/0017-external-module-processes.md)): any
  executable speaking the JSON-lines stdio protocol ([docs/module-protocol.md](docs/module-protocol.md))
  is loaded from `[modules.external.<id>]` with a lazy start, a `hello` handshake (`apiVersion: 1`),
  a 3 s per-call timeout and kill + lazy respawn after a timeout or crash; secrets stay in the
  module's own CLI config, never in hive's config. Example:

  ```toml
  [modules]
  enabled = ["demo", "nexus"]

  [modules.external.nexus]
  command = "hive-mod-nexus"
  args = []
  env = ["PATH=/home/me/.local/bin:/usr/bin:/bin"]
  ```
- the action confirmation flow: an `ActionDialog` built from `ActionSpec` (text, duration and
  select fields), a dry-run payload preview, explicit confirmation, cancel that never mutates, and
  a sequential `ActionQueue` with rate-limit pausing and writes audited in `module_actions` with
  unique idempotency keys;
- the universal source-module tab in the GUI: one tab per module with independent
  loading/error/disabled states, grouping by subtitle preserving item order, state/query/label
  filters, item details with action buttons, and a Run agent action that creates a session with
  the item context in its prompt.

The M5 additions provide concurrency and subscriptions (pipeline stepper and hive-side
orchestration were removed in console-only mode):

- `Scheduler` enforces `general.max_concurrent_sessions` (default
  3, editable in Settings → Concurrent sessions and changeable live from Settings or via
  `settings.apply` without restarting the daemon) with a FIFO
  queue of `queued` sessions that start when a slot frees (terminal state, abort or
  close), and prompt/resume of an inactive session are refused with a readable error when the
  limit is full; raising the live limit starts queued sessions, lowering it keeps running ones;
  role/subscription routing (`Planner`/`Reviewer` prefer active, coders spread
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
  CI workflow covering formatting, clippy, tests and release build; the release workflow
  (`.github/workflows/release.yml`) builds and publishes the Arch/deb/rpm packages, the tarball
  and `SHA256SUMS` on a `v*` tag.

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/architecture.md](docs/architecture.md) — crate map, process/IPC model, data model and concurrency
- [docs/adr/](docs/adr/) — architecture decision records (ADR 0001–0019)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/testing.md](docs/testing.md) — test layers, task → tests map and conventions
- [docs/roadmap.md](docs/roadmap.md) — beyond v1
- [CHANGELOG.md](CHANGELOG.md) — release notes

## Installation

Requirements:

- Linux with Wayland (X11 and other platforms are not supported);
- a stable Rust toolchain via [rust-toolchain.toml](rust-toolchain.toml) (includes `rustfmt` and
  `clippy` for checks);
- `pi` available in `PATH` with its agent directory at `~/.pi/agent` (the daemon spawns an
  interactive `pi` TUI in a PTY for each session; configure model/thinking/preset and extra flags
  through `[general]` and `[pi].extra_args`);
- `wl-clipboard` (`wl-paste`) for pasting text and images from the Wayland clipboard into the
  console (`Ctrl+V` / `Ctrl+Shift+V`); without it everything else still works, but paste reports
  "clipboard is unavailable" in the status line;
- optional: [Omarchy](https://omarchy.org/) for the bar widget (`omarchy bar put`) — the GUI works
  without it.

### Build from source

```bash
cargo build --release
```

This produces the three release binaries in `target/release/`: `hive` (the GUI), `hived` (the
daemon) and `hive-cli` (scripts, bar-widget focus and diagnostics). Because the workspace also
contains `hive-testkit`, the same build produces the `fake-console` and `fake-pi` testkit binaries
used by the test suite (they are not needed at runtime). Install the three release binaries into `/usr/bin` (or another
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
sudo pacman -U hive-<ver>-1-x86_64.pkg.tar.zst
```

(The package version follows `pkgver` in `PKGBUILD`.)

### Release packages

[GitHub Releases](https://github.com/Klomanton/hive/releases) (published by the release workflow
on a `v*` tag) provide prebuilt Linux x86_64 artifacts and their checksums:

| Artifact | Contents / notes | Install command |
|---|---|---|
| `hive-<ver>-1-x86_64.pkg.tar.zst` | Arch package built from source in CI (`contrib/PKGBUILD`) | `sudo pacman -U hive-<ver>-1-x86_64.pkg.tar.zst` |
| `hive_<ver>-1_amd64.deb` | same layout under `/usr`, `Depends: libc6 (>= 2.35), libgcc-s1` | `sudo dpkg -i hive_<ver>-1_amd64.deb` |
| `hive-<ver>-1.x86_64.rpm` | same layout under `/usr`, `Requires: glibc >= 2.35` | `sudo rpm -U hive-<ver>-1.x86_64.rpm` |
| `hive-<ver>-linux-x86_64.tar.gz` | `hive-<ver>/` with `bin/{hive,hived,hive-cli}`, `lib/systemd/user/hived.service`, `share/applications/hive.desktop`, `share/icons/hicolor/scalable/apps/hive.svg`, `LICENSE`, `README.md` | `sudo tar -xzf hive-<ver>-linux-x86_64.tar.gz --strip-components=1 -C /usr hive-<ver>/bin hive-<ver>/lib hive-<ver>/share` |
| `SHA256SUMS` | sha256 checksums of the four artifacts above | `sha256sum -c SHA256SUMS --ignore-missing` |

- The Arch package is built from source in CI in an `archlinux:base-devel` container; the
  `.deb`, `.rpm` and tarball contain the same portable binaries, built once on Ubuntu 22.04
  (glibc 2.35) and packaged without rebuilding.
- The `.deb` and `.rpm` packages require glibc ≥ 2.35 (the baseline of the Ubuntu 22.04 build).
- Packages install into `/usr/bin`, `/usr/lib/systemd/user`,
  `/usr/share/applications`, `/usr/share/icons/hicolor/scalable/apps` (and
  `/usr/share/doc/hive/LICENSE` for deb/rpm) and ship no maintainer scripts. Enable the user
  unit after installing: `systemctl --user enable --now hived`.
- Release artifacts are not GPG-signed; only `SHA256SUMS` is published.

### Updating

`hive-cli update` checks the latest GitHub Release and installs the Linux x86_64 tarball into the
user prefix `~/.local` without root privileges:

```bash
hive-cli update --check          # report whether a newer release exists
hive-cli update --check --json   # {"current","latest","update_available","asset"}
hive-cli update                  # download, verify and install into ~/.local (no sudo)
```

- `--check` fetches `https://api.github.com/repos/Klomanton/hive/releases/latest`, compares the
  release version with the current one using semver and exits 0 when the check itself succeeds
  (whether or not an update is available); `--json` prints
  `{"current","latest","update_available","asset"}` and is only valid together with `--check`.
- `hive-cli update` (run as your normal user, without `sudo`) downloads
  `hive-<latest>-linux-x86_64.tar.gz` and `SHA256SUMS`, verifies the sha256 checksum and extracts
  the archive in your user session, then installs with the user layout into `~/.local`:
  `~/.local/bin/{hive,hived,hive-cli}`, the systemd user unit
  `~/.local/share/systemd/user/hived.service`, the desktop entry
  `~/.local/share/applications/hive.desktop` and the icon
  `~/.local/share/icons/hicolor/scalable/apps/hive.svg`. In both layouts the installed unit's
  `ExecStart=` is rewritten to the absolute `<prefix>/bin/hived` and the desktop entry's `Exec=`
  to the absolute `<prefix>/bin/hive` (quoted when the prefix contains whitespace); a unit or
  desktop file without those lines is an install error. Files are replaced with a two-phase
  write/rename so existing files stay untouched on failure. After a user-layout install the CLI
  runs a best-effort `systemctl --user daemon-reload`, then restarts the daemon through the shared
  helpers: if `hived` was running before the update, it is stopped and the newly installed
  `<prefix>/bin/hived` is started and waited for; if it was not running, it prints
  `hive daemon is not running` and hints to start it with `hive-cli up`. A restart failure prints
  `hive-cli: binaries updated, but the daemon did not restart: ...` and exits 1.
- `--prefix <dir>` installs into a non-standard prefix. An explicit prefix uses the standard
  system layout (`<prefix>/lib/systemd/user/hived.service`) unless it equals `~/.local`, in which
  case the user layout is used. Without `--prefix`, running as root (euid 0) defaults to `/usr`
  with the system layout. A deliberate system-wide update via root or `--prefix /usr` runs in the
  root context and does not restart your user daemon; restart it manually with
  `hive-cli down && hive-cli up`.
- There is no sudo fallback: `hive-cli update` never runs `sudo`, and the former internal
  `--apply-staged` option is gone (it is rejected as an unknown option, exit 2). A non-writable
  prefix fails with `update failed: ...` (exit 1) and leaves existing files untouched; the error
  suggests choosing a writable prefix such as `~/.local`.
- Put `~/.local/bin` before `/usr/bin` in `PATH`. After a user-layout install the CLI prints a
  stderr note for each of `hive`, `hive-cli` and `hived` whose first match in `PATH` resolves to a
  different file (for example a legacy `/usr/bin/hive`), telling you to put `~/.local/bin` before
  `/usr/bin`. If `hive-cli` itself is shadowed, the next `hive-cli update` runs the old binary.
- Migration from an existing `/usr` or pacman installation: `hive-cli update` installs into
  `~/.local` and leaves the old root-owned `/usr` files untouched. The user desktop entry
  (`~/.local/share/applications/hive.desktop`) and user unit
  (`~/.local/share/systemd/user/hived.service`) override the system ones, and the user-local
  binaries take effect only when `~/.local/bin` precedes `/usr/bin` in `PATH`. Remove the pacman
  package (or keep `PATH` ordered).
- `--json` without `--check` is a usage error (exit 2).
- Updating installs the tarball only (package managers are not used), so on Arch a deliberate
  system-wide update via root/`--prefix /usr` diverges from pacman's database; prefer
  `pacman -U` on the release package (or use the default user-local update and remove the
  package).
- The GUI updates itself as well. It checks the latest release in the background on startup
  (errors are silent) and on demand from Settings → Updates. When a newer release is available,
  an accent `Update <version>` pill appears in the topbar; clicking it opens a modal dialog with
  the installed and available versions, a Release notes button, Close and `Update now`. `Update
  now` downloads the tarball and `SHA256SUMS`, verifies the sha256, extracts and installs with the
  user layout into `~/.local` in a background thread, runs a best-effort
  `systemctl --user daemon-reload` (default prefix only) and restarts `hived` if it was running.
  The dialog shows progress (`Downloading and verifying…`, `Installing files…`,
  `Restarting hived…`) and stays modal and undismissable (Esc and Close are ignored) while
  installing. On success it shows `hive <latest> is installed. Restart Hive to use the new
  version.` with a `Restart Hive` button, which spawns `<prefix>/bin/hive` and exits the current
  process; on failure it shows `Update failed: <message>` with `Retry`. Settings → Updates shows
  the current version, the check/install status (`Installing…`, `Installed <latest>; restart
  Hive`, `Install failed`) and the Check for updates / Update now / Retry buttons.
  `HIVE_UPDATE_API_BASE` overrides the GitHub API base for both the CLI and the GUI.
- There is no automatic update at startup and no automatic rollback: to revert, reinstall the
  previous package or unpack the previous tarball manually.
- Exit codes: `0` success (including up-to-date and a successful check), `1` check/update error or
  daemon restart failure, `2` invalid flags (including the removed `--apply-staged`).

### Bar widget (Omarchy)

Copy the QML plugin into the Omarchy user plugin directory and put it on the bar:

```bash
cp -r contrib/omarchy/plugins/klomanton.hive ~/.config/omarchy/plugins/ \
  && omarchy bar put klomanton.hive --section right
```

The bar widget is not part of the release packages; the packages and tarball install the
binaries, systemd unit, desktop entry and icon into the standard `/usr` paths (`hive-cli` on
`PATH` is used for `focus`).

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
- **The 24 h quota-error log may be empty.** The console supervisor does not parse provider
  output, so provider quota errors are not auto-classified from stream events (that behaviour was
  removed with the native chat/RPC path in ADR 0014); quota-error badges appear only when the
  quota log has entries.
- **Attachments and images are handled inside pi's TUI.** hive has no native chat renderer, so
  image and file attachments are not displayed by hive itself; a clipboard image can be pasted
  as a `/tmp/hive-paste-*` file path (see console controls) and pi then reads that path. Pasted
  image files stay in `/tmp` until cleaned up by the system, and the shell tab's input field
  receives images only (text is pasted by the widget itself).
- **No worktree or git branch support (ADR 0009).** Agents work in the project's current working
  directory; per-task worktrees and branches are not planned — the v1.1 plan of 2026-12-28
  cancelled the worktree tasks (T28–T31) and the no-worktree rule stands.
- **Nexus and Trello modules are not shipped in v1.0** (planned for v1.1). Only the demo module
  (`hive-mod-demo`) ships and is enabled by default.
- **No in-app diff review, commit or push.** Use the shell tab or your own git tooling.
- **Automatic session titles cost one extra model request.** Sessions started with an auto
  placeholder title (`Session N` / `Сессия N`) make one short `pi --print` request using
  `general.default_model` (pi's default when it is empty) in a detached thread with a 30 s
  timeout; sessions created with a custom title make no request, and a failed call falls back to
  the first line of the first user message (ADR 0019).
- **No full-text search across history and no export.** History search covers the session list;
  session text remains in pi's session files.
- **Two built-in theme presets (Calm / Orca Neon) plus light/dark appearance.** Choose the preset
  in Settings → Theme or `theme_preset = "calm" | "neon"` in `[general]` (default `"calm"`);
  custom theme files are not supported. The UI is available in English and Russian; choose the
  language with `language = "en" | "ru"` in `[general]` of the config (default `"en"`).
- **Linux/Wayland only, single user, no remote machines.** No macOS/Windows build; agents run on
  this machine only (remote projects are usable through `ssh` in the shell tab).
- **Console-only sessions (no native chat UI).** Agent sessions are interactive `pi` TUIs in a
  PTY: the native markdown chat/timeline, `pi --mode rpc` integration, blocking prompt dialogs,
  pipeline stepper/verdict, model/thinking pickers and hive-side orchestration were removed.
  Model, thinking and preset come from config (`[general] default_model/default_thinking/
  default_preset`) and `pi.extra_args`; use pi's own TUI controls inside the console.
- **The shell tab terminal backend is a minimal PTY** (`libc::forkpty` with plain-text screen
  output), not a full terminal emulator; shell applications that need cursor addressing or
  advanced terminal features may render imperfectly. Session consoles use the raw PTY + `vt100`
  renderer in the Orca terminal palette instead.

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # green test suite
scripts/test-foundation.sh          # fmt + clippy + tests, as in CI
scripts/test-spec.sh                # per-task ignored-skeleton summary: 0/0 for all tasks
cargo test --workspace -- --ignored # runs the manual draw_bench perf benchmark (no ignored skeletons)
cargo test -p hive-ui --test draw_bench --release -- --ignored --nocapture  # ~6–11 ms/frame console bench
```

Standalone acceptance/debug scripts (see [docs/testing.md](docs/testing.md) for details):

- `scripts/soak.sh [--fast|--seconds N|--sessions N|--scenario NAME]` — private `hived` +
  fake-console soak (default 2 hours / 8 sessions, `--fast` = 300 s acceptance run, RSS ≤ 300 MB).
- `scripts/install-check.sh` — build the Arch package, stage it in a temp root, check layout and
  run the staged daemon through `hive-cli up`/`doctor`/`status`/`down` in a hermetic sandbox.
- `scripts/demo-scenario.sh [--skip-cargo-tests]` — headless demo of the spec §17.1 phases with
  fake-console (install sanity/doctor, projects/sessions, console input, stop/resume, demo module,
  console e2e, shell tab, bar status/focus, shutdown).

v1.0 has no ignored test skeletons; see [docs/testing.md](docs/testing.md) for the test layers,
task → tests map and conventions.

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths, scheduling, subs
  hive-store/     SQLite schema, migrations, repositories, busy retry
  hive-ipc/       daemon <-> client protocol (JSONL, methods, events, seq)
  hive-daemon/    hived binary: unix socket, console supervisor, event stream, modules/notify, scheduler
  hive-cli/       hive-cli binary: scripts, bar widget focus, diagnostics
  hive-mod-api/   embeddable module contract (Module, Item, ActionSpec, registry)
  hive-mod-demo/  demo module for v1 (fixtures, dry-run, rate limit)
  hive-update/    GitHub release check, sha256 verification, two-phase installer
  hive-ui/        GUI binary hive + view models, vt100 console canvas (Iced 0.14)
  hive-term/      console RawPty backend + shell terminal pane (libc::forkpty PTY)
  hive-testkit/   fake-console, fake-pi and shared fixtures
contrib/          PKGBUILD, rpm spec, systemd user unit, desktop entry/icon, Omarchy bar widget
docs/             spec, plan, architecture, ADRs, testing, roadmap
scripts/          test, soak and release packaging helpers
```

License: MIT.
