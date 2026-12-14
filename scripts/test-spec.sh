#!/usr/bin/env bash
# Red specification skeletons (tests marked #[ignore]). They are expected to fail until the
# corresponding tasks T3-T6 are implemented; this script always exits 0.
set -uo pipefail
cd "$(dirname "$0")/.."

echo "== spec skeletons: cargo test --workspace -- --ignored =="
if cargo test --workspace -- --ignored; then
    echo
    echo "result: all specification skeletons passed"
else
    echo
    echo "result: specification skeletons failed (expected while T3-T6 are open)"
fi

exit 0
