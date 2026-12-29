# ADR 0018: User-local install and GUI-driven updates

- **Status:** Accepted (2026-12-29, user-local install and GUI-driven updates; supersedes the
  install location, sudo fallback and GUI notice-only parts of ADR 0015, closes the installation
  part of roadmap T66)

## Context

ADR 0015 added `hive-cli update` with `/usr` as the default prefix. A normal user could not write
to `/usr`, so the CLI fell back to running a root helper (`sudo … update --apply-staged <dir>
--prefix <prefix>`) only to install the already verified files. That required `sudo`, a root
helper mode with no network or version check, and a disconnect between the user's daemon and the
root installation context. The GUI could only point the user at the CLI command; installing an
update from the app was not possible.

A per-user installation under `~/.local` matches how the rest of hive works (per-user daemon,
user systemd unit, config/data in `~/.config/hive` and `~/.local/share/hive`) and needs no root
privileges. systemd's user manager already searches `~/.local/share/systemd/user` (it precedes
`/usr/lib/systemd/user` on `systemctl --user`'s `UnitPath`), and desktop environments search
`~/.local/share/applications` before the system directory.

## Decision

**Install layouts.** `hive-update` exposes `InstallLayout { System, User }`, `user_prefix()`
(`$HOME/.local`) and `layout_for_prefix(prefix)` (`User` only when `prefix` equals the user
prefix, ignoring a trailing slash; `System` otherwise).

- `InstallLayout::User` installs binaries `<prefix>/bin/{hive,hived,hive-cli}`, the desktop entry
  `<prefix>/share/applications/hive.desktop`, the icon
  `<prefix>/share/icons/hicolor/scalable/apps/hive.svg` and the systemd user unit
  `<prefix>/share/systemd/user/hived.service`.
- `InstallLayout::System` keeps the existing layout with the user unit at
  `<prefix>/lib/systemd/user/hived.service`. Release packages (tarball, `.deb`, `.rpm`,
  `PKGBUILD`) are unchanged and still install under `/usr`.
- In both layouts the installed unit's `ExecStart=` line is rewritten to the absolute
  `<prefix>/bin/hived` and the desktop entry's `Exec=` line to the absolute `<prefix>/bin/hive`
  (quoted when the prefix contains whitespace). A missing `ExecStart=`/`Exec=` line is an install
  error. The two-phase write-temp-then-rename install is unchanged.
- `UpdateError::PermissionDenied` no longer suggests running with sudo; its text is
  `permission denied writing <dir> (choose a writable prefix such as ~/.local)`.

**CLI `hive-cli update`.** Without `--prefix`, a non-root user installs into `$HOME/.local` with
the `User` layout; as root (euid 0) the default stays `/usr` with the `System` layout. An explicit
`--prefix <dir>` uses `layout_for_prefix(prefix)`. The `sudo` fallback and the internal
`--apply-staged` mode are removed entirely (`--apply-staged` is now an unknown option, exit 2).
After a `User` install the CLI runs a best-effort `systemctl --user daemon-reload`. If `hived`
was running before the update, it is stopped and `<prefix>/bin/hived` is started through the
shared daemon helpers; if it was not running, the CLI prints `hive daemon is not running` and hints
to start it with `hive-cli up`. A restart failure prints `hive-cli: binaries updated, but the daemon did
not restart: ...` and exits 1. After the install it prints a stderr note for each of `hive`,
`hive-cli` and `hived` whose first match in `PATH` resolves to a different file (for example a
legacy `/usr/bin/hive`), telling the user to put `~/.local/bin` before `/usr/bin`. `--check`,
`--json`, `--prefix=<dir>`, exit codes 0/1/2 and `HIVE_UPDATE_API_BASE` are unchanged.

**Shared daemon helpers.** A new `hive_update::daemon` module with blocking IPC helpers:
`daemon_alive(socket)`, `stop_daemon(socket)`, `start_daemon(binary, socket)`,
`restart_daemon(prefix, socket)` and `reload_user_manager()` (best-effort
`systemctl --user daemon-reload`, errors and a missing `systemctl` ignored).

**GUI-driven updates.** The GUI installs updates itself instead of pointing at the CLI.
`UpdateState` gains `Installing { latest, phase: InstallPhase }` (phases `Downloading`,
`Installing`, `Restarting`), `Installed { latest }` and `InstallFailed { latest, message }`. The
update dialog has `Update now` / `Retry` / `Restart Hive` buttons, shows progress and errors, and
stays modal and undismissable (Esc and Close are ignored) while installing. The GUI downloads,
verifies sha256 and extracts the release, installs with `InstallLayout::User` into the user
prefix, reloads the user systemd manager (only for the real default prefix, not in tests that
override the prefix) and restarts `hived` if it was running. `Restart Hive` spawns
`<prefix>/bin/hive` and exits the current process. Settings → Updates shows install/retry buttons
and the install statuses. `HIVE_UPDATE_API_BASE` still applies. GUI strings exist in English and
Russian (`Update now`/`Обновить сейчас`, `Retry`/`Повторить`, `Restart Hive`/`Перезапустить
Hive`, `Update failed: {message}`/`Не удалось обновить: {message}`).

**PATH ordering and migration.** `~/.local/bin` must come before `/usr/bin` in `PATH`; otherwise
the legacy `/usr/bin/hive-cli` shadows the updated CLI (the next `hive-cli update` runs the old
binary) and the CLI prints the shadow note. Existing `/usr` (and pacman) installations are not
removed by an update: the old root-owned files stay, while
`~/.local/share/applications/hive.desktop` and `~/.local/share/systemd/user/hived.service`
override the system desktop entry and unit. To migrate, remove the pacman package (or other
system install) or keep `~/.local/bin` ordered before `/usr/bin`.

## Consequences

- Updating needs no root privileges and no `sudo` fallback; the CLI and GUI share one install
  path and one daemon restart helper module.
- Release package artifacts and their `/usr` layout are unchanged; package managers still install
  system-wide.
- Rollback is still manual (reinstall the previous package or unpack the previous tarball by
  hand): there is no automatic rollback or automatic update at startup.
- A system-wide update remains possible deliberately by running `hive-cli update` as root or with
  an explicit `--prefix` (which uses the system layout unless it equals `~/.local`).
- Old `/usr` installs are only shadowed by the user-local ones when `PATH` is ordered correctly;
  an unordered `PATH` keeps running the legacy binaries, which is why the CLI warns on stderr.
- The GUI now installs and restarts `hived`, but a running GUI process still needs `Restart Hive`
  to switch to the new binary; installation failures leave the existing prefix untouched thanks
  to the two-phase install.
