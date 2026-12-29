# ADR 0015: Release packages and updater

- **Status:** Accepted (post-v1.0, release packaging, `hive-cli update` and GUI update notice; partially closes roadmap T66; install location, sudo fallback removal and GUI installation superseded by ADR 0018)

## Context

Until now installing hive meant building from source or running `makepkg` on an Arch checkout.
Users on other distributions had no prebuilt artifacts, and updating meant repeating the build
manually. The owner wants downloadable release artifacts plus a simple, self-contained update
path that needs no server infrastructure and no telemetry.

Constraints and decisions taken by the owner:

- releases are published on GitHub Releases for a `v*` tag;
- binaries are built once and packaged for several formats, except Arch which builds from source;
- artifacts are checksummed with SHA256SUMS but not GPG-signed;
- the updater installs the tarball only and does not drive `pacman`/`dpkg`/`rpm`.

## Decision

**Release packages.** `.github/workflows/release.yml` runs on a `v*` tag (and on manual
`workflow_dispatch` with an optional `tag` input). A `verify` job checks that the tag matches
`[workspace.package] version` in `Cargo.toml` and `pkgver` in `contrib/PKGBUILD`
(`scripts/check-release-version.sh`) and runs `scripts/test-foundation.sh`. Then:

- `linux-tarball` (Ubuntu 22.04, glibc 2.35) builds the release binaries once and
  `scripts/package-tarball.sh` creates `hive-<ver>-linux-x86_64.tar.gz` with a single top-level
  `hive-<ver>/` directory (`bin/{hive,hived,hive-cli}`, `lib/systemd/user/hived.service`,
  `share/applications/hive.desktop`, `share/icons/hicolor/scalable/apps/hive.svg`, `LICENSE`,
  `README.md`);
- `deb-package` and `rpm-package` (Ubuntu 22.04) repackage those same prebuilt binaries without
  rebuilding: `scripts/package-deb.sh` produces `hive_<ver>-1_amd64.deb`
  (`Depends: libc6 (>= 2.35), libgcc-s1`) and `scripts/package-rpm.sh` with
  `contrib/rpm/hive.spec` produces `hive-<ver>-1.x86_64.rpm` (`Requires: glibc >= 2.35`), both
  with the same `/usr` layout and no maintainer scripts;
- `arch-package` builds `hive-<ver>-1-x86_64.pkg.tar.zst` from source in an
  `archlinux:base-devel` container (`contrib/PKGBUILD`, unprivileged `makepkg`);
- `release` aggregates the four artifacts, writes `SHA256SUMS` (sha256 of every artifact) and
  creates or updates the GitHub Release with notes extracted from `CHANGELOG.md` for that
  version (`scripts/release-notes.sh`).

**Updater.** The new `hive-update` crate implements the update protocol and
`hive-cli update [--check] [--json] [--prefix <dir>]` exposes it:

- fetch `https://api.github.com/repos/Klomanton/hive/releases/latest`
  (`HIVE_UPDATE_API_BASE` overrides the API base for tests and mirrors);
- compare the release version with the running version using semver;
- download the matching tarball and `SHA256SUMS` from the release assets, verify the tarball's
  sha256, extract it safely (reject path traversal, absolute paths and symlinks; bounded size
  and entry count);
- install `bin/{hive,hived,hive-cli}` and the systemd unit, desktop entry and icon into
  `<prefix>` using a two-phase write-temp-then-rename pass, so a failure leaves existing files
  untouched;
- **Superseded by ADR 0018:** this ADR originally defaulted to `/usr`, fell back to
  `sudo -- <current hive-cli> update --apply-staged <extracted-root> --prefix <prefix>` when the
  prefix was not writable, and installed files into `/usr` under sudo. The rootless default is
  now a non-root user prefix `~/.local` with the user layout (`share/systemd/user`), the sudo
  fallback and `--apply-staged` mode are removed, and an explicit `--prefix` uses the system
  layout unless it equals `~/.local`; root still defaults to `/usr`;
- after the files are installed, the daemon is restarted through the shared
  `hive_update::daemon` helpers: if `hived` was running before the update it is stopped by
  protocol and the new `<prefix>/bin/hived` is started and awaited; if it was not running, a hint
  is printed. A restart failure reports that the binaries were updated and exits 1; a user-layout
  install also runs a best-effort `systemctl --user daemon-reload`;
- a root install into `/usr` runs in the root context and does not restart the user's daemon;
  restart the user daemon manually with `hive-cli down && hive-cli up` after a deliberate
  system-wide update.

`--check` only reports whether an update is available and exits 0 on a successful check
(regardless of the result); `--json` prints
`{"current","latest","update_available","asset"}` (with `asset: null` when up to date) and is
only accepted together with `--check`. Errors exit 1 and invalid flags exit 2.

**GUI update notice.** The GUI (`crates/hive-ui/src/updater.rs`,
`views/update_dialog.rs`) runs the same `hive_update::check_latest` check in a background thread
when `App::new()` starts (errors are silent) and on demand from the Settings Updates block, which
also shows the installed version and the check status; `HIVE_UPDATE_API_BASE` applies to the GUI
as well. When an update is available, an accent `Update <version>` pill in the topbar opens a
modal dialog with the installed/available versions, a Release notes button and the install
action. **Superseded by ADR 0018:** the dialog originally showed only the `hive-cli update`
command with a note about sudo, and the GUI never installed binaries; the dialog now installs the
update into the user prefix itself (progress, `Update now`/`Retry`/`Restart Hive`, modal lock
during installation) and Settings → Updates has the same install/retry actions.

**Signing.** Packages and the tarball are not GPG-signed; only `SHA256SUMS` is published. This is
an explicit owner decision to avoid maintaining a signing key and key distribution for now.

**Deliberately deferred.** Automatic update at startup and rollback of a failed update (ADR 0018
makes installation user-triggered from the GUI or `hive-cli update`, but still manual), and
package-manager integration (the updater never calls `pacman`/`dpkg`/`rpm`). Schema migrations on
upgrade already exist in `hive-store` and run when the new `hived` opens the database.

## Consequences

- A single Linux x86_64 build on Ubuntu 22.04 is the baseline: `.deb`, `.rpm` and the tarball
  require glibc >= 2.35, so older distributions (for example Debian 11 with glibc 2.31) cannot
  run them until a newer/older baseline or a musl build is provided.
- The Arch package is built from source in CI and can differ from the portable tarball binaries;
  after ADR 0018 a normal `hive-cli update` installs into `~/.local` and leaves pacman-owned
  `/usr` files alone, but a deliberate system-wide update (as root or `--prefix /usr`) on Arch
  overwrites files tracked by pacman and diverges from pacman's database, so Arch users are
  expected to prefer `pacman -U` on the release package (or remove the package before using
  user-local updates).
- GitHub's API rate limit (60 unauthenticated requests per hour) can make `update --check` fail
  with HTTP 403; a mirror or test server can be selected via `HIVE_UPDATE_API_BASE`.
- There is no automatic update at startup and no automatic rollback: installation is
  user-triggered from the GUI dialog or `hive-cli update` (ADR 0018); if the new daemon fails to
  restart after a successful file replacement, the CLI or GUI reports the error and the user
  reinstalls the previous package or tarball manually.
- Without a signature, `SHA256SUMS` downloaded from the same release protects against transfer
  corruption, not against a compromised GitHub account or release; trust is anchored in GitHub
  TLS and repository access control.
- The updater replaces binaries and unit/desktop/icon files only; user config and data in
  `~/.config/hive` and `~/.local/share/hive` are untouched.

Tests live in `crates/hive-update/tests/update.rs` (mock GitHub server: version comparison,
checksum mismatch, unsafe archive entries, two-phase install, user/system layouts with absolute
`Exec` rewriting and quoting, idempotent reinstall, missing `Exec` line, `layout_for_prefix`,
daemon helpers), `crates/hive-cli/tests/update.rs` (`--check`/`--json`, user-local default install
without sudo, unwritable prefix, PATH shadow warning, `--prefix`, `--prefix=<dir>`,
`--apply-staged` rejection, daemon restart, exit codes 0/1/2) and
`crates/hive-cli/tests/release_packaging.rs` (packaging scripts, tarball layout, optional
dpkg/rpmbuild builds, release workflow job dependencies). GUI tests live in
`crates/hive-ui/tests/update_notice.rs` (7 tests: startup-only check, mock API check, topbar pill
and update dialog, up-to-date, silent failure, Settings Updates block, overlay/Esc) and
`crates/hive-ui/tests/update_install.rs` (10 tests: install success and restart action, checksum
mismatch, duplicate/dismiss ignored while installing, idle/up-to-date install ignored, no-daemon
restart skip, Settings install/retry buttons and status texts, `CheckUpdates` ignored while
installing with the install still succeeding or keeping its failure message, a missing user
prefix failing with a readable message before any download, and the new update messages
translated in both languages). `hive-cli/tests/update.rs` runs in a temp sandbox with `HOME`,
`XDG_*` and `XDG_RUNTIME_DIR` pointed at it and a stub `systemctl` shim (plus a stub `sudo`) on
`PATH`, so `systemctl --user daemon-reload` and any sudo call are recorded, not executed.
