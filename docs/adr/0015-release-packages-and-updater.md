# ADR 0015: Release packages and updater

- **Status:** Accepted (post-v1.0, release packaging, `hive-cli update` and GUI update notice; partially closes roadmap T66)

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
  `<prefix>` (default `/usr`) using a two-phase write-temp-then-rename pass, so a failure leaves
  existing files untouched;
- keep installation and daemon restart separated by privilege context: `hive-cli update` is run
  by the user, who downloads, verifies, extracts and (when the prefix is writable) installs
  directly. If the prefix is not writable and the process is not root, it runs
  `sudo -- <current hive-cli> update --apply-staged <extracted-root> --prefix <prefix>` with
  inherited stdio so sudo can prompt; the temporary extraction directory stays alive until sudo
  returns, and a failure or missing `sudo` leaves existing files untouched. `--apply-staged` is an
  internal install-only mode with no network access or version check: it validates the staged
  tree (required `bin/{hive,hived,hive-cli}` and a safe regular-file layout) and applies the same
  two-phase install into `<prefix>`;
- after the files are installed, the parent process (in the user's context) restarts the daemon:
  if `hived` was running before the update it is stopped by protocol and the new
  `<prefix>/bin/hived` is started and awaited; if it was not running, a hint is printed. A restart
  failure reports that the binaries were updated and exits 1;
- `sudo hive-cli update` still installs files into `/usr`, but it runs in the root context and
  does not restart the user's daemon; when no daemon is found in the root context it prints the
  hint `restart your user daemon with: hive-cli down && hive-cli up`.

`--check` only reports whether an update is available and exits 0 on a successful check
(regardless of the result); `--json` prints
`{"current","latest","update_available","asset"}` (with `asset: null` when up to date) and is
only accepted together with `--check`. Errors exit 1 and invalid flags exit 2.

**GUI update notice.** The GUI (`crates/hive-ui/src/updater.rs`,
`views/update_dialog.rs`) runs the same `hive_update::check_latest` check in a background thread
when `App::new()` starts (errors are silent) and on demand from the Settings Updates block, which
also shows the installed version and the check status; `HIVE_UPDATE_API_BASE` applies to the GUI
as well. When an update is available, an accent `Update <version>` pill in the topbar opens a
modal dialog with the installed/available versions, the `hive-cli update` command, a note about
sudo and restarting `hived`, and a Release notes button. The GUI never installs binaries:
installation stays in `hive-cli update`.

**Signing.** Packages and the tarball are not GPG-signed; only `SHA256SUMS` is published. This is
an explicit owner decision to avoid maintaining a signing key and key distribution for now.

**Deliberately deferred.** Automatic installation/rollback of a failed update (the GUI only
notices available updates and points at `hive-cli update`), and package-manager integration (the
updater never calls `pacman`/`dpkg`/`rpm`). Schema migrations on upgrade already exist in
`hive-store` and run when the new `hived` opens the database.

## Consequences

- A single Linux x86_64 build on Ubuntu 22.04 is the baseline: `.deb`, `.rpm` and the tarball
  require glibc >= 2.35, so older distributions (for example Debian 11 with glibc 2.31) cannot
  run them until a newer/older baseline or a musl build is provided.
- The Arch package is built from source in CI and can differ from the portable tarball binaries;
  running `hive-cli update` on Arch overwrites files tracked by pacman and diverges from
  pacman's database, so Arch users are expected to prefer `pacman -U` on the release package.
- GitHub's API rate limit (60 unauthenticated requests per hour) can make `update --check` fail
  with HTTP 403; a mirror or test server can be selected via `HIVE_UPDATE_API_BASE`.
- There is no automatic install and no automatic rollback: the GUI only shows that an update is
  available and points at `hive-cli update`; if the new daemon fails to restart after a successful
  file replacement, the command reports the error and the user reinstalls the previous package or
  tarball manually.
- Without a signature, `SHA256SUMS` downloaded from the same release protects against transfer
  corruption, not against a compromised GitHub account or release; trust is anchored in GitHub
  TLS and repository access control.
- The updater replaces binaries and unit/desktop/icon files only; user config and data in
  `~/.config/hive` and `~/.local/share/hive` are untouched.

Tests live in `crates/hive-update/tests/update.rs` (mock GitHub server: version comparison,
checksum mismatch, unsafe archive entries, two-phase install), `crates/hive-cli/tests/update.rs`
(`--check`/`--json`, install into `--prefix`, `--apply-staged`, `--prefix=<dir>`, daemon restart,
exit codes 0/1/2) and `crates/hive-cli/tests/release_packaging.rs` (packaging scripts, tarball
layout, optional dpkg/rpmbuild builds, release workflow job dependencies). GUI update notice
tests live in `crates/hive-ui/tests/update_notice.rs` (7 tests: startup-only check, mock API check,
topbar pill and update dialog, up-to-date, silent failure, Settings Updates block, overlay/Esc).
