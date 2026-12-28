#!/usr/bin/env bash
# Build the hive Debian package from prebuilt binaries.
#
#   scripts/package-deb.sh <version> <bin-dir> <out-dir>
#
# Expects <bin-dir> to contain hive, hived and hive-cli; writes
# <out-dir>/hive_<version>-1_amd64.deb. Installs into:
#   /usr/bin/hive, /usr/bin/hived, /usr/bin/hive-cli
#   /usr/lib/systemd/user/hived.service
#   /usr/share/applications/hive.desktop
#   /usr/share/icons/hicolor/scalable/apps/hive.svg
#   /usr/share/doc/hive/LICENSE
# The package has no maintainer scripts.
set -euo pipefail

usage() {
  echo "usage: scripts/package-deb.sh <version> <bin-dir> <out-dir>" >&2
}

die() {
  echo "package-deb: $*" >&2
  exit 1
}

if [[ $# -ne 3 ]]; then
  usage
  exit 1
fi

VERSION="$1"
BIN_DIR="$2"
OUT_DIR="$3"

[[ -n "$VERSION" ]] || die "version must not be empty"

if ! command -v dpkg-deb >/dev/null 2>&1; then
  die "dpkg-deb not found in PATH; install the dpkg package to build .deb packages"
fi

[[ -d "$BIN_DIR" ]] || die "binary directory not found: $BIN_DIR"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

for bin in hive hived hive-cli; do
  [[ -f "$BIN_DIR/$bin" ]] || die "missing binary: $BIN_DIR/$bin"
done

for file in \
  contrib/systemd/hived.service \
  contrib/hive.desktop \
  contrib/hive.svg \
  LICENSE; do
  [[ -f "$REPO_ROOT/$file" ]] || die "missing required file: $REPO_ROOT/$file"
done

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/hive-deb.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

chmod 0755 "$STAGE"
install -d -m 0755 "$STAGE/DEBIAN"
install -d -m 0755 \
  "$STAGE/usr/bin" \
  "$STAGE/usr/lib/systemd/user" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps" \
  "$STAGE/usr/share/doc/hive"

install -m 0755 "$BIN_DIR/hive" "$STAGE/usr/bin/hive"
install -m 0755 "$BIN_DIR/hived" "$STAGE/usr/bin/hived"
install -m 0755 "$BIN_DIR/hive-cli" "$STAGE/usr/bin/hive-cli"

install -m 0644 "$REPO_ROOT/contrib/systemd/hived.service" \
  "$STAGE/usr/lib/systemd/user/hived.service"
install -m 0644 "$REPO_ROOT/contrib/hive.desktop" \
  "$STAGE/usr/share/applications/hive.desktop"
install -m 0644 "$REPO_ROOT/contrib/hive.svg" \
  "$STAGE/usr/share/icons/hicolor/scalable/apps/hive.svg"
install -m 0644 "$REPO_ROOT/LICENSE" "$STAGE/usr/share/doc/hive/LICENSE"

cat >"$STAGE/DEBIAN/control" <<EOF
Package: hive
Version: ${VERSION}-1
Architecture: amd64
Section: utils
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1
Maintainer: hive maintainers <klomanton@users.noreply.github.com>
Homepage: https://github.com/Klomanton/hive
Description: desktop workspace for pi agents
 Hive is a Linux/Wayland desktop workspace for pi agents: projects,
 long-lived console sessions in a daemon-owned PTY, session history and
 notifications.
EOF
chmod 0644 "$STAGE/DEBIAN/control"

mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/hive_${VERSION}-1_amd64.deb"

dpkg-deb --root-owner-group --build "$STAGE" "$OUT_FILE" >/dev/null

echo "$OUT_FILE"
