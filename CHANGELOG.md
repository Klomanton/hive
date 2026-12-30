# Changelog

All notable changes to hive are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.7] - 2026-12-30

### Fixed

- **Console terminal snapshot on re-attach**: `sessions.terminal` now returns a synthesized terminal
  state instead of the raw 512 KiB output-ring tail — on the alternate screen `ESC[?1049h` plus the
  formatted screen (`state_formatted()`), on the primary screen the input modes
  (`input_mode_formatted()`) followed by the ring tail — so a GUI that re-attaches to a running
  session (tab switch, window reopen, update) restores the full screen and the child's terminal
  modes; in particular mouse reporting is no longer lost, so mouse-wheel scrolling in the `pi`
  console keeps working after a re-attach.

## [0.4.6] - 2026-12-29

### Removed

- **Terminal tab in the top navigation bar**: the workspace nav no longer shows a «Терминал» /
  "Terminal" tab; the terminal page stays reachable from the session context menu
  ("Open terminal") and the command palette, and the unused `terminal_button` translation key is
  gone.

## [0.4.5] - 2026-12-29

### Added

- **Persisted GUI tab state**: closing and reopening the GUI window restores the open session tabs
  in saved order with the saved active tab (`$XDG_STATE_HOME/hive/ui-state.json`, versioned JSON,
  atomic writes), including tabs of sessions that stopped while the window was closed; live
  sessions missing from the saved list are appended, unknown ids are pruned with a stale active
  fallback, and a missing/corrupt/unknown-version file falls back to all live sessions. Local
  (no daemon) mode never writes the file.

## [0.4.4] - 2026-12-29

### Added

- **Automatic session titles**: a session that starts with an auto placeholder title (`Session N` /
  `Сессия N`, or empty) gets a short title generated from the first user message in pi's session
  JSONL file by a one-shot `pi --print` call (restricted flags, `general.default_model`, 30 s
  timeout, detached thread); when the call fails, the title falls back to the first line of that
  message. Custom titles (module item titles, `sessions.rename`) are never replaced and a session
  is never re-titled twice (ADR 0019).
- **Live History refresh**: `sessions.updated` now also updates an already-open History view
  (`HistoryView::upsert`), so generated titles (and other summary changes) appear in the open
  tab, the session header and the history list without reopening the page.

## [0.4.3] - 2026-12-29

### Changed

- **Live concurrency limit**: the Settings concurrency limit is now applied to the running daemon
  immediately via the new `settings.apply` IPC method (raising the limit starts queued sessions,
  lowering it keeps running ones; no daemon restart required).

## [0.4.2] - 2026-12-29

### Fixed

- **Console mouse input behind modal overlays**: console mouse selection and wheel scroll
  messages are ignored while a modal overlay is open and any active console selection is
  cleared when an overlay opens, so a click or drag on the backdrop no longer selects or copies
  hidden console text and the wheel no longer scrolls the hidden console's history.
- **Selection drag with live output**: live output arriving mid-drag keeps the selection so the
  drag keeps highlighting and the copy on release works on a streaming console; once the drag
  has ended, new output clears the selection as before so a stale highlight cannot copy text
  that no longer matches it.
- **Selection highlight on styled cells**: selected cells with their own ANSI background or
  inverse video are tinted toward the selection colour instead of hiding it behind the cell
  background, so the highlight stays visible everywhere.
- **Lost pointer release**: the drag state resets when the window loses focus, the cursor leaves
  the window or a move arrives without a pointer position, so a missed release no longer leaves
  the drag active and extends the selection on hover; moves inside the same cell publish one
  update.
- **Selection text edge cases**: whitespace-only selections are copied instead of being dropped
  as empty, and the clamped endpoints are re-normalized after the grid shrinks.
- **`wl-copy` writes**: clipboard writes are serialized so rapid copies finish in call order,
  and the wait is bounded by the real clipboard timeout instead of overrunning it by up to
  100 ms.

## [0.4.1] - 2026-12-29

### Added

- **Console mouse selection with copy-on-select**: dragging the mouse selects terminal cells
  (single or multiple rows, wrapped lines joined without extra newlines, reversed drags
  normalized, selections made while scrolled back address the displayed history rows) and the
  selected text is copied automatically to the clipboard on release through `wl-copy`
  (`HIVE_WL_COPY` overrides the binary, bounded by the clipboard timeout).

### Fixed

- **Console mouse wheel in full-screen programs**: when the child application enables mouse
  reporting (for example `pi` in fullscreen mode), the console forwards mouse-wheel scrolling to
  the PTY as terminal mouse reports (SGR `\x1b[<64;x;yM`/`65` by default) instead of consuming
  it for local history; otherwise the wheel keeps scrolling local scrollback as before.
- **Console text and cursor misalignment**: the console font size is pinned to 13.3333 px so
  the shaped text advance equals `CELL_WIDTH` (8.0 px); previously a 0.2 px per-character drift
  shifted text left of the cell grid and made the cursor appear to run to the right.

## [0.4.0] - 2026-12-29

### Added

- **Concurrent session limit in Settings**: the Settings window exposes the
  `[general] max_concurrent_sessions` limit (default 3) as a numeric field with validation
  (integer ≥ 1); saving writes it to `config.toml` and the daemon picks it up after a restart.
- **Rootless user-local updates (ADR 0018)**: `hive-cli update` now installs into `$HOME/.local`
  by default for non-root users with the new `InstallLayout::User` (`bin/{hive,hived,hive-cli}`,
  `share/systemd/user/hived.service`, `share/applications/hive.desktop`,
  `share/icons/hicolor/scalable/apps/hive.svg`), runs a best-effort
  `systemctl --user daemon-reload` and restarts a running `hived` through the shared
  `hive_update::daemon` helpers. The root default stays `/usr` with the system layout, and an
  explicit `--prefix` uses the system layout unless it equals `~/.local`. Release packages are
  unchanged.
- **GUI-driven updates (ADR 0018)**: the update dialog now downloads, verifies, extracts and
  installs into the user prefix itself, shows progress (`Downloading and verifying…`,
  `Installing files…`, `Restarting hived…`), reports errors and offers `Update now` / `Retry` /
  `Restart Hive`; it stays modal and undismissable (Esc and Close ignored) while installing, and
  `Restart Hive` spawns `<prefix>/bin/hive` and exits the current process. Settings → Updates
  shows install/retry buttons and install statuses; strings exist in English and Russian.
- **Absolute Exec in installed unit and desktop entry**: both layouts rewrite `ExecStart=` to the
  absolute `<prefix>/bin/hived` and `Exec=` to the absolute `<prefix>/bin/hive` (quoted when the
  prefix contains whitespace); a missing `ExecStart=`/`Exec=` line is an install error.
- **PATH shadow note**: after a user-layout install `hive-cli update` prints a stderr note for
  each of `hive`, `hive-cli` and `hived` whose first match in `PATH` resolves to a different file
  (for example a legacy `/usr/bin/hive`), telling the user to put `~/.local/bin` before
  `/usr/bin`.

### Changed

- **Updater error wording**: `PermissionDenied` no longer suggests running with sudo and instead
  points at a writable prefix such as `~/.local`; the two-phase temp/rename install, `--check`,
  `--json`, `--prefix=<dir>`, exit codes 0/1/2 and `HIVE_UPDATE_API_BASE` are unchanged.

### Removed

- **sudo fallback and `--apply-staged`**: `hive-cli update` never runs `sudo`; the internal
  install-only `--apply-staged` mode is gone and is rejected as an unknown option (exit 2). An
  unwritable prefix exits 1 and leaves existing files untouched.

## [0.3.3] - 2026-12-29

### Added

- **External module processes (T78)**: `[modules.external.<id>]` loads any executable that
  speaks the JSON-lines stdio protocol ([docs/module-protocol.md](docs/module-protocol.md),
  [ADR 0017](docs/adr/0017-external-module-processes.md)) with a lazy start, a `hello`
  handshake (`apiVersion: 1`), a 3 s per-call timeout and kill + lazy respawn after a timeout
  or crash; secrets stay in the module's own CLI config and are rejected in hive's config.
  Ships with the `fake-module` test fixture; the Nexus/Trello module processes themselves are
  v1.1 (T79-T81).

### Fixed

- **GUI CPU usage in the console**: the console canvas now fills the viewport (`Length::Fill`;
  the default was 100x100 and clipped the cursor and underlines), and the terminal background
  is painted by the surrounding container (the full-canvas background fill primitive in
  `ConsoleProgram::draw` is gone). In vendored `iced_tiny_skia`, canvas text moved from
  infinite to finite bounds and frame clip bounds: the height and visible bounds are finite
  now, while a canvas run still carries `max_width = inf` and clamps non-finite extents to
  `1.0e9` when culling against damage. `draw_text` computes conservative ink bounds honouring
  text alignment, reuses the already-installed clip mask whenever the element clip matches
  it instead of clearing/refilling the whole mask for every text run, and damage diffing
  compares `Item::Group` primitives deeply (with a 1 px text damage margin) so unchanged
  canvas geometry and unchanged console rows no longer trigger full-canvas repaints. Empty
  (zero-area) glyphs such as spaces are remembered in a negative glyph cache instead of
  re-rasterizing through swash every frame, the console view drops invisible trailing spaces
  from text runs (keeping inner spaces and underlined blank cells), and plain solid quads
  without shadow, border or rounded corners are cropped to the damage region and filled
  without the full-canvas path under a clip mask when the cropped rect is pixel-aligned
  (fractional quads keep the anti-aliased path). Text groups now store
  `clip_bounds * transformation` like primitive groups, so canvas text shifted
  by a translation is clipped to its real frame; the clip mask is adjusted
  once per text group only when its clip differs from the layer (never per
  ordinary text widget), `Layer::damage` uses the same alignment-aware ink
  bounds and considers changed item transformation/clip bounds, and damage for
  primitives is padded by 1 px (strokes also include half their width). The
  solid-quad fast path requires a pure uniform non-negative scale.

## [0.3.2] - 2026-12-28

### Added

- **Console scrollback**: the agent console keeps 2000 lines of history (`vt100`
  scrollback). Scroll with the mouse wheel over the console or with `Shift+PageUp` /
  `Shift+PageDown` (`Shift+Home` / `Shift+End` jump to the top / live screen); while viewing
  history the cursor is hidden and new output keeps the viewed lines in place, and any console
  input, `attach_replay` or a resize returns to the live screen. `Shift` scroll shortcuts are
  never forwarded to the PTY, and scrolling is disabled in the alternate screen.
- **Paste from the clipboard (text and images)**: `Ctrl+V` and `Ctrl+Shift+V` read the Wayland
  clipboard through `wl-paste` in a background thread (3 s timeout; `HIVE_WL_PASTE` overrides
  the binary). Text is forwarded to the console PTY (wrapped in bracketed paste when the
  terminal enabled that mode, with embedded `\x1b[201~` stripped so pasted text cannot close
  bracketed paste early); images (any `image/*`, PNG preferred, saved with a `.png`, `.jpg`,
  `.webp`, `.gif`, `.bmp` or `.tiff` extension) are written to a private `0600` file
  `/tmp/hive-paste-<YYYYMMDD-HHMMSS>-<pid>.<ext>` and the file path plus a space is inserted
  into the console instead. On the Terminal page an image appends its path (space-separated
  from existing input) to the input field. An empty clipboard (including `wl-paste`'s
  "Nothing is copied") is a silent no-op; errors (missing `wl-paste`, timeout, read failure)
  show a localized status line without leaking clipboard contents.
- Keyboard shortcuts overlay: added rows for console scrolling (`Shift+PageUp`/`Shift+PageDown`)
  and paste (`Ctrl+V`), localized in English and Russian.

### Fixed

- **GUI CPU usage**: three fixes bring idle/streaming CPU down from ~64 % of a core with three
  sessions:
  - the vendored `iced_tiny_skia` text `Pipeline` now owns a `cosmic_text::SwashCache` and
    reuses it across draws instead of allocating a new cache for every text run (~120 µs each;
    100×40 console frame in the release `draw_bench` is about 6–11 ms/frame depending on the
    style mix, down from 27.9 ms in the initial synthetic measurement);
  - `session.output` of inactive sessions is dropped in the daemon event reader without
    queueing or waking the UI, and inactive consoles detach and replay the daemon ring on
    switch;
  - UI ticks from daemon notifications are coalesced to at most one per 33 ms (the first tick
    after idle still fires immediately).

## [0.3.1] - 2026-12-28

### Fixed

- **Console typing latency**: the GUI background reader thread now wakes the UI tick
  immediately through a condvar when daemon events arrive instead of waiting for the next 50 ms
  tick poll, and console keyboard input is sent by a background pump thread with per-session
  coalescing of queued keystrokes instead of blocking the UI thread on `sessions.input`.
- **Newline in the console**: `Ctrl+Enter` and `Shift+Enter` insert a newline (LF, the terminal
  equivalent of pi's `ctrl+j` binding) while plain `Enter` still submits.
- **Live session statuses from pi**: the daemon spawns pi with `PI_PROGRAM_STATUS=1`, parses its
  OSC 7501 program status reports in the PTY reader thread and updates live session state
  (`working` → `running`, `idle` → `idle`, `blocked`/`done`/`error` → `waiting_user`, with an
  `error` message saved as `last_error`) instead of leaving every session in `running` until exit.

## [0.3.0] - 2026-12-28

### Added

- **Release packaging in CI**: on a `v*` tag (or a manual `workflow_dispatch` with an optional
  `tag` input) the release workflow verifies the tag against `Cargo.toml` and `contrib/PKGBUILD`
  (`scripts/check-release-version.sh`), runs the foundation checks, builds the portable Linux
  x86_64 tarball on Ubuntu 22.04, builds the Arch package from source in an `archlinux:base-devel`
  container, packages the tarball binaries into `.deb` and `.rpm` without rebuilding, and
  publishes all four artifacts with `SHA256SUMS` and notes from `CHANGELOG.md`
  (`scripts/release-notes.sh`) as a GitHub Release (ADR 0015).
- **Update system**: new `hive-update` crate and `hive-cli update [--check] [--json]
  [--prefix <dir>]` check the latest GitHub Release via the GitHub API
  (`HIVE_UPDATE_API_BASE` overrides the base URL), compare semver versions, download the tarball
  and `SHA256SUMS`, verify sha256, install binaries and desktop/systemd/icon files into a prefix
  (default `/usr`) with a two-phase write/rename, and restart a running `hived` from the new
  binaries. `--check` reports availability without installing (exit 0 on a successful check);
  `--json` prints `{"current","latest","update_available","asset"}`; errors exit 1 and invalid
  flags exit 2. There is no automatic rollback and the GUI never installs binaries (installation
  stays in `hive-cli update`); artifacts are not GPG-signed (only `SHA256SUMS`).
- **GUI update notice**: `hive` checks the latest GitHub Release through `hive-update` in a
  background thread on GUI startup (errors are silent); when an update is available an accent
  pill «Update <version>» appears in the topbar and opens a modal dialog with the installed and
  available versions, the `hive-cli update` command (mono), a note about sudo and restarting
  `hived`, and a Release notes button. Settings has an Updates block with the current version,
  check status and a Check for updates button; `HIVE_UPDATE_API_BASE` overrides the API base.
  Installing remains CLI-only (the GUI never installs binaries).

## [0.2.0] - 2026-12-27

Release of the v1.0 milestone with console-only sessions; supersedes the RPC/native-chat
architecture of 0.1.0. Agent sessions are now console-only — every session is an interactive `pi`
TUI in a PTY owned by `hived` (ADR 0014) — together with the Calm / Orca Neon GUI redesign (waves
U1–U4), a Russian/English UI and the Settings window. The earlier RPC and native-chat architecture
of 0.1.0 was removed.

### Added

- **Settings window**: the topbar Settings button opens a modal with the interface
  language (English/Русский), Theme (Calm / Orca Neon), default model and default preset. Language,
  Theme, default model and default preset are selected from searchable dropdowns; the model and
  preset lists are fed by pi's `models-store.json` and `presets.json` from the configured agent
  directory, the current value is kept as an option when absent from the catalog, and the preset
  dropdown includes "No preset" ("Без пресета"). Saving validates the model, writes the values to
  `~/.config/hive/config.toml` under `[general]` (`language`, `theme_preset`, `default_model`,
  `default_preset`) atomically, switches the UI language and theme immediately and applies the
  defaults to new sessions via `sessions.create` without restarting the daemon.
- **Localized UI with runtime language switch**: every UI string in `hive-ui/src/i18n.rs` is now
  a function returning English or Russian according to the global language state
  (`language()`/`set_language()`), with Russian translations for all messages; the config gains
  `language = "en" | "ru"` in `[general]` (default `"en"`).
- **Atomic config save**: `Config::save` serializes the whole config as pretty TOML, creates
  missing parent directories, writes a temporary file in the same directory and renames it into
  place (removing the temporary file on error).

### Changed

- **GUI redesign (waves U1–U4)**: calm graphite design system with the single Orca accent
  (`#ff0055`), Orca cyan links/focus, 14/13/12 typography scale and Lucide icons; redesigned
  topbar with section tabs, searchable 280 px sidebar with project groups and session rows, 50 px
  session header, collapsible 312 px right-hand session context panel (auto-hidden below 1100 px)
  and 28 px status bar with shortcut chips. Added the Ctrl+K command palette (actions, projects,
  open sessions), Ctrl+/ keyboard shortcuts overlay, reusable empty-state cards with primary
  actions on Workspace/History/Sources/Terminal/Subscriptions, and restyled every page and dialog
  with tokens only. Shadows are limited to dialogs/overlays (with the vendored `iced_tiny_skia`
  shadow-clip fix). Settings now has a Theme row with two presets, Calm and Orca Neon, persisted as
  `theme_preset = "calm" | "neon"` in `[general]` (default `"calm"`) and applied immediately on
  save; the console keeps its own Orca terminal palette.

- **Searchable dropdowns everywhere**: every dropdown/select in the UI (Settings language, Theme,
  default model and default preset; History project and state filters) now opens a reusable searchable
  select overlay (`hive-ui/src/select.rs`, `hive-ui/src/views/select.rs`) instead of a plain
  `pick_list`: type-to-filter search over option labels and values, Enter picks the first match,
  and Esc/Cancel close only the select (leaving the settings modal open). This is the standard
  component for any future dropdown/list selection.
- **Daemon-backed project list**: the GUI now loads its project list from the daemon store
  (`state.snapshot`/`projects.list`) instead of rescanning `project_roots` on every start; scanning
  remains only as the offline/local fallback, so added and removed projects persist across restarts.
- **Live-only startup restore**: on startup the GUI restores as open tabs/sidebar rows only
  sessions that are still live (or already open); historical sessions stay only on the History page.
- **Interactive folder picker for adding projects**: the "Add project" button now opens an overlay
  folder browser instead of the manual path text form. Click subfolders to enter them, use Up to
  return to the parent, see a `(git)` marker on repositories, type a path and press Enter to jump
  to it, confirm with "Add this folder", and cancel with Esc.
- **Console-only agent sessions**: every session is now an interactive `pi` TUI running in a PTY
  owned by `hived` (`hive-term::RawPty`, forkpty with winsize before exec, 512 KiB output ring,
  `SIGTERM`→`SIGKILL` process-group cleanup). The GUI attaches via `sessions.terminal`, feeds
  live output from ephemeral `session.output` events into a `vt100` canvas, and forwards keys and
  resizes with `sessions.input`/`sessions.resize`. Model, thinking and preset come from
  `[general] default_model/default_thinking/default_preset` and `pi.extra_args`.
- **Orca terminal palette**: the console always uses the Orca terminal profile (background
  `#101116`, foreground `#00a2ff`, cursor `#9dff00`, ANSI cyberpunk-scarlet palette) independent
  of the app light/dark theme, and clears the full pane with the terminal background before
  drawing cells.
- **Testkit**: added `fake-console` (PTY stand-in with ANSI banner and line protocol) for daemon,
  CLI and GUI console tests; `fake-pi` remains for legacy testkit scenario tests.

### Removed

- `hive-pi` crate, `pi --mode rpc` integration, native markdown chat/timeline and streaming
  renderer, extension UI prompt dialogs and `sessions.ui_response`, model/thinking pickers,
  pipeline stepper/verdict UI, hive-side orchestration (`hive-core::orchestrator`,
  `hive-daemon::orchestrator_task`), plus their tests and fixtures.

### Fixed

- Removing a project with stored sessions failed with a SQLite foreign-key error and the project
  reappeared on restart; project removal now cascade-deletes the project's stored sessions and is
  rejected with a `Conflict` error while the project still has live or queued sessions.
- UI no longer rebuilds/redraws the window 20 times a second while idle — the 50 ms daemon poll
  now emits a tick only when daemon events or background request results arrive (and once a
  second while reconnecting to `hived`), eliminating idle CPU burn and window flicker.
- Dialogs and overlays no longer darken to near-black and lose their header/background after
  hovering rows or scrolling: a vendored `iced_tiny_skia` patch (`[patch.crates-io]` →
  `vendor/iced_tiny_skia`) clips quad shadows to the damage/clip mask instead of stamping them
  unclipped on every partial redraw.

### Known limitations

See [README.md](README.md#known-limitations) for the full v1.0 scope notes, including:

- subscriptions are display-only (no automatic switching);
- the 24 h quota-error log may be empty because the console supervisor does not parse provider
  output, so auto-classification of provider quota errors from stream events is gone since ADR
  0014;
- attachments and images are not shown by hive (they stay inside pi's TUI);
- no worktree or branch support (planned for v1.1);
- Nexus/Trello modules are v1.1 (only the demo module ships);
- custom `colors.toml` theme files are not loaded — only the built-in Calm / Orca Neon presets;
- Linux/Wayland single-user only.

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

[0.4.7]: https://github.com/Klomanton/hive/releases/tag/v0.4.7
[0.4.6]: https://github.com/Klomanton/hive/releases/tag/v0.4.6
[0.4.5]: https://github.com/Klomanton/hive/releases/tag/v0.4.5
[0.4.4]: https://github.com/Klomanton/hive/releases/tag/v0.4.4
[0.4.3]: https://github.com/Klomanton/hive/releases/tag/v0.4.3
[0.4.2]: https://github.com/Klomanton/hive/releases/tag/v0.4.2
[0.4.1]: https://github.com/Klomanton/hive/releases/tag/v0.4.1
[0.4.0]: https://github.com/Klomanton/hive/releases/tag/v0.4.0
[0.3.3]: https://github.com/Klomanton/hive/releases/tag/v0.3.3
[0.3.2]: https://github.com/Klomanton/hive/releases/tag/v0.3.2
[0.3.1]: https://github.com/Klomanton/hive/releases/tag/v0.3.1
[0.3.0]: https://github.com/Klomanton/hive/releases/tag/v0.3.0
[0.2.0]: https://github.com/Klomanton/hive/releases/tag/v0.2.0
[0.1.0]: https://github.com/Klomanton/hive/releases/tag/v0.1.0
