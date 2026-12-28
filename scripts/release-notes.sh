#!/usr/bin/env bash
# Print the CHANGELOG.md section for a release version.
#
#   scripts/release-notes.sh <version>
#
# Extracts the body of `## [<version>] ...` up to the next `## [` heading. When
# the changelog has no section for the version, prints a short fallback
# (`Release v<version>`) instead. Only writes to stdout.
set -euo pipefail

usage() {
  echo "usage: scripts/release-notes.sh <version>" >&2
}

die() {
  echo "release-notes: $*" >&2
  exit 1
}

if [[ $# -ne 1 ]]; then
  usage
  exit 1
fi

VERSION="${1#v}"
[[ -n "$VERSION" ]] || die "version must not be empty"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

CHANGELOG="$REPO_ROOT/CHANGELOG.md"
[[ -f "$CHANGELOG" ]] || die "missing $CHANGELOG"

NOTES="$(awk -v ver="$VERSION" '
  BEGIN { found = 0; prefix = "## [" ver "]" }
  {
    if (substr($0, 1, 4) == "## [") {
      if (found) exit
      if (substr($0, 1, length(prefix)) == prefix) {
        next_char = substr($0, length(prefix) + 1, 1)
        if (next_char == "" || next_char == " " || next_char == "\t") {
          found = 1
          print
          next
        }
      }
    }
    if (found) print
  }
  END { }
' "$CHANGELOG" | awk '
  { lines[NR] = $0 }
  END {
    last = NR
    while (last > 0 && lines[last] ~ /^[[:space:]]*$/) last--
    for (i = 1; i <= last; i++) print lines[i]
  }
')"

if [[ -z "${NOTES//[[:space:]]/}" ]]; then
  echo "Release v$VERSION"
  exit 0
fi

printf '%s\n' "$NOTES"
