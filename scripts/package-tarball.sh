#!/usr/bin/env bash
# Build the hive release tarball from prebuilt binaries.
#
#   scripts/package-tarball.sh <version> <bin-dir> <out-dir>
#
# Expects <bin-dir> to contain hive, hived and hive-cli (release binaries) and
# writes <out-dir>/hive-<version>-linux-x86_64.tar.gz with a single top-level
# directory hive-<version>/ containing:
#   bin/hive, bin/hived, bin/hive-cli        (0755)
#   lib/systemd/user/hived.service           (0644)
#   share/applications/hive.desktop          (0644)
#   share/icons/hicolor/scalable/apps/hive.svg (0644)
#   LICENSE, README.md                       (0644)
set -euo pipefail

usage() {
  echo "usage: scripts/package-tarball.sh <version> <bin-dir> <out-dir>" >&2
}

die() {
  echo "package-tarball: $*" >&2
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
  LICENSE \
  README.md; do
  [[ -f "$REPO_ROOT/$file" ]] || die "missing required file: $REPO_ROOT/$file"
done

TOP="hive-$VERSION"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/hive-tarball.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p \
  "$STAGE/$TOP/bin" \
  "$STAGE/$TOP/lib/systemd/user" \
  "$STAGE/$TOP/share/applications" \
  "$STAGE/$TOP/share/icons/hicolor/scalable/apps"

install -m 0755 "$BIN_DIR/hive" "$STAGE/$TOP/bin/hive"
install -m 0755 "$BIN_DIR/hived" "$STAGE/$TOP/bin/hived"
install -m 0755 "$BIN_DIR/hive-cli" "$STAGE/$TOP/bin/hive-cli"

install -m 0644 "$REPO_ROOT/contrib/systemd/hived.service" \
  "$STAGE/$TOP/lib/systemd/user/hived.service"
install -m 0644 "$REPO_ROOT/contrib/hive.desktop" \
  "$STAGE/$TOP/share/applications/hive.desktop"
install -m 0644 "$REPO_ROOT/contrib/hive.svg" \
  "$STAGE/$TOP/share/icons/hicolor/scalable/apps/hive.svg"
install -m 0644 "$REPO_ROOT/LICENSE" "$STAGE/$TOP/LICENSE"
install -m 0644 "$REPO_ROOT/README.md" "$STAGE/$TOP/README.md"

mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/hive-$VERSION-linux-x86_64.tar.gz"

tar --sort=name --owner=0 --group=0 --numeric-owner \
  -czf "$OUT_FILE" -C "$STAGE" "$TOP"

echo "$OUT_FILE"
