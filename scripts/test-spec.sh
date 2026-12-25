#!/usr/bin/env bash
# Red specification skeletons (tests marked #[ignore = "blocked by Tn"]).
#
# Runs every ignored test in the workspace with `--no-fail-fast`, captures the
# output and prints a compact summary grouped by blocked task. Counts of
# passed/failed tests per task are derived from the `test ... ok/FAILED` lines
# and the `#[ignore = "blocked by Tn"]` attributes in crates/*/tests/*.rs.
#
# Contract: this script ALWAYS exits 0, even when skeletons fail (expected
# while the corresponding v1 tasks are open) or when the test build fails. The
# summary is printed to stdout; on a build failure the tail of the cargo output
# is printed for diagnosis.
set -uo pipefail
cd "$(dirname "$0")/.."

tasks="T8 T9 T10 T11 T12 T13 T14 T18 T19 T20 T21 T22 T23 T24 T72 T73 T74"

tmpdir=$(mktemp -d)
trap 'rm -rf "$tmpdir"' EXIT
map="$tmpdir/task-map.tsv"
out="$tmpdir/cargo-test.log"

# Map test function name -> blocked task from source attributes.
awk '
/^#\[test\]/ { pending = 1; task = ""; next }
/^#\[ignore = "blocked by T[0-9]+"\]/ {
    if (pending) {
        t = $0
        sub(/^.*blocked by /, "", t)
        sub(/".*$/, "", t)
        task = t
    }
    next
}
/^fn [A-Za-z0-9_]+ *\(/ {
    if (pending) {
        name = $2
        sub(/\(.*/, "", name)
        if (task != "") printf "%s\t%s\n", name, task
        pending = 0
        task = ""
    }
    next
}
' crates/*/tests/*.rs > "$map"

echo "== spec skeletons: cargo test --workspace --no-fail-fast -- --ignored =="
if CARGO_TERM_COLOR=never cargo test --workspace --no-fail-fast -- --ignored > "$out" 2>&1; then
    cargo_status=0
else
    cargo_status=$?
fi

if ! grep -Eq '^test [^ ]+ \.\.\. (ok|FAILED)$' "$out"; then
    echo
    if [ "$cargo_status" -eq 0 ]; then
        for t in $tasks; do
            printf "  %-4s passed=0 failed=0\n" "$t"
        done
        printf "  %-4s passed=0 failed=0\n" "ALL"
        echo "result: no ignored skeletons remain (all tasks 0/0)"
        exit 0
    fi
    echo "result: cargo test -- --ignored failed before running tests (exit $cargo_status)"
    echo "---- cargo output (last 60 lines) ----"
    tail -n 60 "$out"
    exit 0
fi

awk -v order="$tasks" '
    NR == FNR { task_of[$1] = $2; next }
    /^test [^ ]+ \.\.\. (ok|FAILED)$/ {
        name = $2
        status = $4
        t = task_of[name]
        if (t == "") t = "unmapped"
        if (status == "ok") { passed[t]++; all_passed++ }
        else { failed[t]++; all_failed++ }
        seen[t] = 1
        next
    }
    END {
        n = split(order, tasks, " ")
        for (i = 1; i <= n; i++) {
            t = tasks[i]
            p = passed[t] + 0
            f = failed[t] + 0
            if (f == 0 && p > 0) mark = "  [green]"
            else if (p == 0 && f > 0) mark = "  [red]"
            else mark = ""
            printf "  %-4s passed=%d failed=%d%s\n", t, p, f, mark
            delete seen[t]
        }
        for (t in seen) {
            printf "  %-4s passed=%d failed=%d  [unmapped]\n", t, passed[t] + 0, failed[t] + 0
        }
        printf "  %-4s passed=%d failed=%d\n", "ALL", all_passed + 0, all_failed + 0
    }
' "$map" "$out"

echo "result: spec skeleton summary printed (exit 0 always)"
exit 0
