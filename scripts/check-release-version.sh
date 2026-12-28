#!/usr/bin/env bash
# Verify that a release tag `vX.Y.Z` matches the workspace version in
# Cargo.toml ([workspace.package] version), pkgver in contrib/PKGBUILD and the
# default `_hive_version` in contrib/rpm/hive.spec.
#
#   scripts/check-release-version.sh <tag>
#
# On success prints the bare version (X.Y.Z) and exits 0; on a malformed tag
# or a mismatch prints an explanation to stderr and exits 1.
set -euo pipefail

usage() {
  echo "usage: scripts/check-release-version.sh <tag>" >&2
}

die() {
  echo "check-release-version: $*" >&2
  exit 1
}

if [[ $# -ne 1 ]]; then
  usage
  exit 1
fi

TAG="$1"
TAG_RE='^v([0-9]+)\.([0-9]+)\.([0-9]+)$'

if [[ ! "$TAG" =~ $TAG_RE ]]; then
  die "invalid release tag '$TAG': expected vX.Y.Z (for example v0.2.0)"
fi
VERSION="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

CARGO_TOML="$REPO_ROOT/Cargo.toml"
PKGBUILD="$REPO_ROOT/contrib/PKGBUILD"
RPM_SPEC="$REPO_ROOT/contrib/rpm/hive.spec"

[[ -f "$CARGO_TOML" ]] || die "missing $CARGO_TOML"
[[ -f "$PKGBUILD" ]] || die "missing $PKGBUILD"
[[ -f "$RPM_SPEC" ]] || die "missing $RPM_SPEC"

CARGO_VERSION="$(awk '
  /^\[/ { in_section = ($0 == "[workspace.package]"); next }
  in_section && /^[[:space:]]*version[[:space:]]*=/ {
    line = $0
    sub(/^[^=]*=[[:space:]]*/, "", line)
    gsub(/["[:space:]]/, "", line)
    print line
    exit
  }
' "$CARGO_TOML")"
[[ -n "$CARGO_VERSION" ]] || die "cannot read version from [workspace.package] in Cargo.toml"

PKGBUILD_VERSION="$(sed -n 's/^pkgver=//p' "$PKGBUILD" | head -n 1)"
[[ -n "$PKGBUILD_VERSION" ]] || die "cannot read pkgver from contrib/PKGBUILD"

RPM_VERSION="$(sed -n 's/^%{!?_hive_version:%global _hive_version[[:space:]][[:space:]]*\([0-9][0-9.]*\)}.*$/\1/p' "$RPM_SPEC" | head -n 1)"
[[ -n "$RPM_VERSION" ]] || die "cannot read default _hive_version from contrib/rpm/hive.spec"

status=0
if [[ "$CARGO_VERSION" != "$VERSION" ]]; then
  echo "check-release-version: tag $TAG is $VERSION but Cargo.toml [workspace.package] version is $CARGO_VERSION" >&2
  status=1
fi
if [[ "$PKGBUILD_VERSION" != "$VERSION" ]]; then
  echo "check-release-version: tag $TAG is $VERSION but contrib/PKGBUILD pkgver is $PKGBUILD_VERSION" >&2
  status=1
fi
if [[ "$RPM_VERSION" != "$VERSION" ]]; then
  echo "check-release-version: tag $TAG is $VERSION but contrib/rpm/hive.spec default _hive_version is $RPM_VERSION" >&2
  status=1
fi

if [[ $status -ne 0 ]]; then
  exit 1
fi

echo "$VERSION"
