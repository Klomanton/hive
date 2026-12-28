#!/usr/bin/env bash
# Build the hive RPM package from prebuilt binaries.
#
#   scripts/package-rpm.sh <version> <bin-dir> <out-dir>
#
# Expects <bin-dir> to contain hive, hived and hive-cli; builds the spec
# contrib/rpm/hive.spec with rpmbuild in a temporary _topdir and copies
# <out-dir>/hive-<version>-1.x86_64.rpm out of it.
set -euo pipefail

usage() {
  echo "usage: scripts/package-rpm.sh <version> <bin-dir> <out-dir>" >&2
}

die() {
  echo "package-rpm: $*" >&2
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

if ! command -v rpmbuild >/dev/null 2>&1; then
  die "rpmbuild not found in PATH; install rpm-build (Fedora) or rpm (Debian/Ubuntu) to build .rpm packages"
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
  contrib/rpm/hive.spec \
  LICENSE; do
  [[ -f "$REPO_ROOT/$file" ]] || die "missing required file: $REPO_ROOT/$file"
done

TOPDIR="$(mktemp -d "${TMPDIR:-/tmp}/hive-rpm.XXXXXX")"
trap 'rm -rf "$TOPDIR"' EXIT

install -d -m 0755 \
  "$TOPDIR/BUILD" \
  "$TOPDIR/RPMS" \
  "$TOPDIR/SOURCES" \
  "$TOPDIR/SPECS" \
  "$TOPDIR/SRPMS"

cp "$BIN_DIR/hive" "$BIN_DIR/hived" "$BIN_DIR/hive-cli" "$TOPDIR/SOURCES/"
cp "$REPO_ROOT/contrib/systemd/hived.service" \
  "$REPO_ROOT/contrib/hive.desktop" \
  "$REPO_ROOT/contrib/hive.svg" \
  "$REPO_ROOT/LICENSE" \
  "$TOPDIR/SOURCES/"
cp "$REPO_ROOT/contrib/rpm/hive.spec" "$TOPDIR/SPECS/hive.spec"

rpmbuild -bb \
  --define "_topdir $TOPDIR" \
  --define "_hive_version $VERSION" \
  "$TOPDIR/SPECS/hive.spec"

BUILT_RPM="$TOPDIR/RPMS/x86_64/hive-${VERSION}-1.x86_64.rpm"
[[ -f "$BUILT_RPM" ]] || die "rpmbuild did not produce $BUILT_RPM"

mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/hive-${VERSION}-1.x86_64.rpm"
cp "$BUILT_RPM" "$OUT_FILE"

echo "$OUT_FILE"
