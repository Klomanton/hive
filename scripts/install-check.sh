#!/usr/bin/env bash
# Installation acceptance check (T24): build the Arch package, stage it into a
# temporary root and verify layout, metadata and runtime behaviour of the
# packaged binaries. Nothing is installed into the real system and the real
# ~/.config, ~/.local and ~/.cache are never touched.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO_ROOT=$(pwd -P)

usage() {
    cat <<'USAGE'
usage: scripts/install-check.sh [--package <path>] [--skip-package] [--help]

Build the hive package with `makepkg -f --nodeps --noconfirm` in contrib/,
extract it into a temporary staging root and check the installation from
scratch:

  1. package layout: usr/bin/hive, usr/bin/hived, usr/bin/hive-cli are
     executable; usr/lib/systemd/user/hived.service, hive.desktop, hive.svg
     and usr/share/licenses/hive/LICENSE are present;
  2. metadata: desktop-file-validate on hive.desktop and
     systemd-analyze verify on hived.service when those tools are available
     (otherwise reported as SKIP);
  3. runtime in a hermetic sandbox (temporary HOME and XDG/HIVE directories):
     `hive-cli --version` / `hived --version` print the package version,
     `hive-cli up` starts the staged hived (HIVE_HIVED_BIN), the socket exists
     with mode 0600, `hive-cli doctor --json` reports ok=true with no failed
     checks, `hive-cli status --json` reports the daemon running and
     `hive-cli down` stops it and removes the socket.

The script prints a PASS/FAIL/SKIP checklist and a final `RESULT: PASS` or
`RESULT: FAIL` line; it exits 0 only when no step failed.

options:
  -h, --help          show this help and exit
      --package PATH  reuse a prebuilt package instead of running makepkg
      --skip-package  reuse HIVE_INSTALL_CHECK_PKG instead of running makepkg

environment:
  HIVE_INSTALL_CHECK_SKIP_PACKAGE=1  do not run makepkg; reuse HIVE_INSTALL_CHECK_PKG
  HIVE_INSTALL_CHECK_PKG=<path>      prebuilt hive-*.pkg.tar.zst package path

requirements:
  bash, python3, and either makepkg (unless a prebuilt package is supplied)
  plus bsdtar or tar with zstd. desktop-file-validate and systemd-analyze are
  optional: when missing their checks print SKIP.

All package artifacts and sandbox files live in a temporary directory that is
removed on exit; no files are installed into /usr and the real user
directories are not touched.
USAGE
}

SKIP_PACKAGE="${HIVE_INSTALL_CHECK_SKIP_PACKAGE:-0}"
PREBUILT_PKG="${HIVE_INSTALL_CHECK_PKG:-}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --package)
            if [ "$#" -lt 2 ]; then
                echo "install-check: --package needs a path" >&2
                exit 2
            fi
            PREBUILT_PKG="$2"
            SKIP_PACKAGE=1
            shift
            ;;
        --skip-package)
            SKIP_PACKAGE=1
            ;;
        *)
            echo "install-check: unknown option \`$1\`" >&2
            echo "install-check: try \`scripts/install-check.sh --help\`" >&2
            exit 2
            ;;
    esac
    shift
done

FAILS=0
step_pass() {
    echo "PASS: $*"
}

step_fail() {
    echo "FAIL: $*"
    FAILS=$((FAILS + 1))
}

step_skip() {
    echo "SKIP: $*"
}

finish() {
    if [ "$FAILS" -eq 0 ]; then
        echo "RESULT: PASS"
        exit 0
    fi
    echo "RESULT: FAIL"
    exit 1
}

WORK=""
STAGE=""
RAN_MAKEPKG=0
CONTRIB_SRC_PREEXISTED=0
CONTRIB_PKG_PREEXISTED=0
PRE_PKGS=""

stop_sandbox_daemon() {
    local cli="${STAGE:-}/usr/bin/hive-cli"
    if [ -n "${STAGE:-}" ] && [ -x "$cli" ] && [ -n "${HIVE_RUNTIME_DIR:-}" ] \
        && [ -S "$HIVE_RUNTIME_DIR/hived.sock" ]; then
        "$cli" down >/dev/null 2>&1 || true
    fi
    if [ -n "${HIVE_RUNTIME_DIR:-}" ] && [ -f "$HIVE_RUNTIME_DIR/hived.pid" ]; then
        local pid
        local i=0
        pid=$(cat "$HIVE_RUNTIME_DIR/hived.pid" 2>/dev/null || true)
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            if tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null | grep -Fq "${STAGE:-}/usr/bin/hived"; then
                kill "$pid" 2>/dev/null || true
                while [ "$i" -lt 20 ] && kill -0 "$pid" 2>/dev/null; do
                    sleep 0.1
                    i=$((i + 1))
                done
                if kill -0 "$pid" 2>/dev/null; then
                    kill -9 "$pid" 2>/dev/null || true
                fi
            fi
        fi
    fi
}

cleanup() {
    local code=$?
    local artifact name
    trap - EXIT
    set +e
    stop_sandbox_daemon
    if [ -n "${WORK:-}" ] && [ -d "$WORK" ]; then
        rm -rf "$WORK"
    fi
    if [ "$RAN_MAKEPKG" = 1 ]; then
        cd "$REPO_ROOT" || true
        if [ "$CONTRIB_SRC_PREEXISTED" = 0 ] && [ -e contrib/src ]; then
            rm -rf contrib/src
        fi
        if [ "$CONTRIB_PKG_PREEXISTED" = 0 ] && [ -e contrib/pkg ]; then
            rm -rf contrib/pkg
        fi
        for artifact in contrib/*.pkg.tar.zst*; do
            [ -e "$artifact" ] || continue
            name=$(basename "$artifact")
            if ! printf '%s\n' "$PRE_PKGS" | grep -Fxq "$name"; then
                rm -f "$artifact"
            fi
        done
    fi
    exit "$code"
}

snapshot_contrib() {
    if [ -e "$REPO_ROOT/contrib/src" ]; then
        CONTRIB_SRC_PREEXISTED=1
    fi
    if [ -e "$REPO_ROOT/contrib/pkg" ]; then
        CONTRIB_PKG_PREEXISTED=1
    fi
    PRE_PKGS=$(find "$REPO_ROOT/contrib" -maxdepth 1 -type f -name '*.pkg.tar.zst*' -printf '%f\n' 2>/dev/null || true)
}

if ! command -v python3 >/dev/null 2>&1; then
    step_fail "python3 is required to parse doctor/status JSON"
    finish
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/hive-install-check.XXXXXX")
trap cleanup EXIT

EXPECTED_VERSION=$(awk -F= '/^pkgver=/{print $2; exit}' "$REPO_ROOT/contrib/PKGBUILD")
if ! [[ "$EXPECTED_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]]; then
    step_fail "cannot read pkgver from contrib/PKGBUILD"
    finish
fi

# -- 1. package -------------------------------------------------------------------------------

if [ "$SKIP_PACKAGE" = 1 ]; then
    if [ -z "$PREBUILT_PKG" ]; then
        step_fail "HIVE_INSTALL_CHECK_SKIP_PACKAGE=1 requires HIVE_INSTALL_CHECK_PKG=<existing package>"
        finish
    fi
    if [ ! -f "$PREBUILT_PKG" ]; then
        step_fail "prebuilt package not found: $PREBUILT_PKG"
        finish
    fi
    PKG=$(cd "$(dirname "$PREBUILT_PKG")" && pwd -P)/$(basename "$PREBUILT_PKG")
    step_pass "reusing prebuilt package $PKG"
else
    if ! command -v makepkg >/dev/null 2>&1; then
        step_fail "makepkg not found; install pacman/base-devel or reuse a package with HIVE_INSTALL_CHECK_SKIP_PACKAGE=1"
        finish
    fi
    snapshot_contrib
    RAN_MAKEPKG=1
    PKGDEST="$WORK/pkgdest"
    BUILDDIR="$WORK/build"
    SRCDEST="$WORK/src"
    LOGDEST="$WORK/log"
    mkdir -p "$PKGDEST" "$BUILDDIR" "$SRCDEST" "$LOGDEST"
    if (cd "$REPO_ROOT/contrib" \
        && PKGDEST="$PKGDEST" BUILDDIR="$BUILDDIR" SRCDEST="$SRCDEST" LOGDEST="$LOGDEST" \
            makepkg -f --nodeps --noconfirm) >"$WORK/makepkg.log" 2>&1; then
        step_pass "makepkg -f --nodeps --noconfirm built the package"
    else
        step_fail "makepkg failed (log tail below)"
        tail -n 30 "$WORK/makepkg.log" | sed 's/^/  | /' || true
        finish
    fi
    PKG=$(find "$PKGDEST" -maxdepth 1 -type f -name 'hive-*.pkg.tar.zst' ! -name '*debug*' | sort | head -n 1)
    if [ -z "$PKG" ] || [ ! -f "$PKG" ]; then
        step_fail "no hive-*.pkg.tar.zst package found in $PKGDEST"
        finish
    fi
    step_pass "package artifact: $(basename "$PKG")"
fi

# -- 2. extract and verify layout -------------------------------------------------------------

STAGE="$WORK/stage"
mkdir -p "$STAGE"
if command -v bsdtar >/dev/null 2>&1; then
    if bsdtar -xf "$PKG" -C "$STAGE" 2>"$WORK/extract.err"; then
        step_pass "extracted package with bsdtar"
    else
        step_fail "bsdtar -xf failed: $(tr '\n' ' ' < "$WORK/extract.err")"
        finish
    fi
elif command -v tar >/dev/null 2>&1 && command -v zstd >/dev/null 2>&1; then
    if tar --zstd -xf "$PKG" -C "$STAGE" 2>"$WORK/extract.err"; then
        step_pass "extracted package with tar --zstd"
    else
        step_fail "tar --zstd -xf failed: $(tr '\n' ' ' < "$WORK/extract.err")"
        finish
    fi
else
    step_fail "neither bsdtar nor tar+zstd is available to extract $PKG"
    finish
fi

missing=()
for rel in usr/bin/hive usr/bin/hived usr/bin/hive-cli; do
    if [ ! -f "$STAGE/$rel" ] || [ ! -x "$STAGE/$rel" ]; then
        missing+=("$rel")
    fi
done
if [ "${#missing[@]}" -eq 0 ]; then
    step_pass "installed binaries present and executable: usr/bin/hive, usr/bin/hived, usr/bin/hive-cli"
else
    step_fail "missing or non-executable installed binaries: ${missing[*]}"
fi

missing=()
for rel in \
    usr/lib/systemd/user/hived.service \
    usr/share/applications/hive.desktop \
    usr/share/icons/hicolor/scalable/apps/hive.svg \
    usr/share/licenses/hive/LICENSE; do
    if [ ! -f "$STAGE/$rel" ]; then
        missing+=("$rel")
    fi
done
if [ "${#missing[@]}" -eq 0 ]; then
    step_pass "installed metadata present: systemd user unit, desktop entry, icon, LICENSE"
else
    step_fail "missing installed metadata files: ${missing[*]}"
fi

# -- 3. validate metadata when tools are available --------------------------------------------

if command -v desktop-file-validate >/dev/null 2>&1; then
    if desktop_out=$(LC_ALL=C desktop-file-validate "$STAGE/usr/share/applications/hive.desktop" 2>&1); then
        desktop_rc=0
    else
        desktop_rc=$?
    fi
    desktop_bad=$(printf '%s\n' "$desktop_out" | grep -v '^[[:space:]]*$' | grep -v 'contains more than one main category' || true)
    if [ "$desktop_rc" -eq 0 ] && [ -z "$desktop_out" ]; then
        step_pass "desktop-file-validate: hive.desktop is valid"
    elif [ -n "$desktop_out" ] && [ -z "$desktop_bad" ]; then
        step_pass "desktop-file-validate: hive.desktop is valid (harmless hint: two main categories)"
    else
        step_fail "desktop-file-validate rejected hive.desktop (rc=$desktop_rc): $(printf '%s' "$desktop_out" | tr '\n' ' ')"
    fi
else
    step_skip "desktop-file-validate not installed; skipped .desktop validation"
fi

if command -v systemd-analyze >/dev/null 2>&1; then
    if unit_out=$(LC_ALL=C systemd-analyze verify "$STAGE/usr/lib/systemd/user/hived.service" 2>&1); then
        unit_rc=0
    else
        unit_rc=$?
    fi
    unit_bad=$(printf '%s\n' "$unit_out" | grep -v '^[[:space:]]*$' | grep -v '/usr/bin/hived' || true)
    if [ "$unit_rc" -eq 0 ] && [ -z "$unit_out" ]; then
        step_pass "systemd-analyze verify: hived.service is valid"
    elif [ -n "$unit_out" ] && [ -z "$unit_bad" ]; then
        step_pass "systemd-analyze verify: hived.service is valid (expected: /usr/bin/hived is not installed on this host)"
    else
        step_fail "systemd-analyze verify rejected hived.service (rc=$unit_rc): $(printf '%s' "$unit_out" | tr '\n' ' ')"
    fi
else
    step_skip "systemd-analyze not installed; skipped systemd unit validation"
fi

# -- 4. run staged binaries in a hermetic sandbox ---------------------------------------------

SANDBOX="$WORK/sandbox"
mkdir -p \
    "$SANDBOX/home/.config" \
    "$SANDBOX/home/.local/share" \
    "$SANDBOX/home/.local/state" \
    "$SANDBOX/home/.cache" \
    "$SANDBOX/config" \
    "$SANDBOX/data" \
    "$SANDBOX/state" \
    "$SANDBOX/run"
export HOME="$SANDBOX/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_CACHE_HOME="$HOME/.cache"
export HIVE_CONFIG_DIR="$SANDBOX/config"
export HIVE_DATA_DIR="$SANDBOX/data"
export HIVE_STATE_DIR="$SANDBOX/state"
export HIVE_RUNTIME_DIR="$SANDBOX/run"
export XDG_RUNTIME_DIR="$SANDBOX/run"
export PATH="$STAGE/usr/bin:$PATH"
export HIVE_HIVED_BIN="$STAGE/usr/bin/hived"
SOCKET="$HIVE_RUNTIME_DIR/hived.sock"

if cli_version=$("$STAGE/usr/bin/hive-cli" --version 2>&1) \
    && [ "$cli_version" = "hive-cli $EXPECTED_VERSION" ]; then
    step_pass "hive-cli --version prints hive-cli $EXPECTED_VERSION"
else
    step_fail "hive-cli --version: expected 'hive-cli $EXPECTED_VERSION', got '${cli_version:-}'"
fi

if daemon_version=$("$STAGE/usr/bin/hived" --version 2>&1) \
    && [ "$daemon_version" = "hived $EXPECTED_VERSION" ]; then
    step_pass "hived --version prints hived $EXPECTED_VERSION"
else
    step_fail "hived --version: expected 'hived $EXPECTED_VERSION', got '${daemon_version:-}'"
fi

STARTED=0
if up_out=$("$STAGE/usr/bin/hive-cli" up 2>&1); then
    STARTED=1
    step_pass "hive-cli up: $(printf '%s' "$up_out" | tr '\n' ' ')"
else
    step_fail "hive-cli up failed: $(printf '%s' "$up_out" | tr '\n' ' ')"
fi

if [ "$STARTED" = 1 ]; then
    if [ -S "$SOCKET" ]; then
        socket_mode=$(stat -c '%a' "$SOCKET")
        if [ "$socket_mode" = 600 ]; then
            step_pass "daemon socket exists at $SOCKET with mode 0600"
        else
            step_fail "daemon socket mode is $socket_mode, expected 600"
        fi
    else
        step_fail "daemon socket missing at $SOCKET"
    fi

    if "$STAGE/usr/bin/hive-cli" doctor --json >"$WORK/doctor.json" 2>"$WORK/doctor.err"; then
        doctor_rc=0
    else
        doctor_rc=$?
    fi
    if [ "$doctor_rc" -eq 0 ] && python3 - "$WORK/doctor.json" >"$WORK/doctor.parsed" 2>&1 <<'PY'
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as handle:
        data = json.load(handle)
except Exception as exc:
    print("invalid JSON: %s" % exc)
    raise SystemExit(1)

checks = data.get("checks") if isinstance(data, dict) else None
if not isinstance(checks, list):
    print("missing checks array")
    raise SystemExit(1)
failed = [
    check.get("name")
    for check in checks
    if isinstance(check, dict) and check.get("status") == "fail"
]
summary = data.get("summary") if isinstance(data, dict) else None
summary_fail = summary.get("fail") if isinstance(summary, dict) else None
ok = data.get("ok") is True and summary_fail == 0 and not failed
if not ok:
    print("ok=%r summary.fail=%r failed_checks=%r" % (data.get("ok"), summary_fail, failed))
raise SystemExit(0 if ok else 1)
PY
    then
        step_pass "hive-cli doctor --json: ok=true with zero failed checks"
    else
        detail=$(tr '\n' ' ' < "$WORK/doctor.parsed" 2>/dev/null || true)
        if [ -s "$WORK/doctor.err" ]; then
            detail="$detail stderr: $(tr '\n' ' ' < "$WORK/doctor.err")"
        fi
        step_fail "hive-cli doctor --json failed (rc=$doctor_rc): $detail"
    fi

    if "$STAGE/usr/bin/hive-cli" status --json >"$WORK/status.json" 2>"$WORK/status.err"; then
        status_rc=0
    else
        status_rc=$?
    fi
    if [ "$status_rc" -eq 0 ] && python3 - "$WORK/status.json" "$EXPECTED_VERSION" >"$WORK/status.parsed" 2>&1 <<'PY'
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as handle:
        data = json.load(handle)
except Exception as exc:
    print("invalid JSON: %s" % exc)
    raise SystemExit(1)

daemon = data.get("daemon") if isinstance(data, dict) else None
if not isinstance(daemon, dict) or daemon.get("running") is not True:
    print("daemon.running=%r" % (daemon or {}).get("running"))
    raise SystemExit(1)
if daemon.get("version") != sys.argv[2]:
    print("daemon.version=%r expected %r" % (daemon.get("version"), sys.argv[2]))
    raise SystemExit(1)
PY
    then
        step_pass "hive-cli status --json: daemon running with version $EXPECTED_VERSION"
    else
        detail=$(tr '\n' ' ' < "$WORK/status.parsed" 2>/dev/null || true)
        if [ -s "$WORK/status.err" ]; then
            detail="$detail stderr: $(tr '\n' ' ' < "$WORK/status.err")"
        fi
        step_fail "hive-cli status --json failed (rc=$status_rc): $detail"
    fi

    if down_out=$("$STAGE/usr/bin/hive-cli" down 2>&1); then
        down_rc=0
    else
        down_rc=$?
    fi
    if [ "$down_rc" -eq 0 ] && [ ! -e "$SOCKET" ]; then
        step_pass "hive-cli down: daemon stopped and socket removed"
    else
        step_fail "hive-cli down failed (rc=$down_rc): socket still present=$([ -e "$SOCKET" ] && echo yes || echo no): $(printf '%s' "$down_out" | tr '\n' ' ')"
    fi
else
    step_skip "daemon runtime checks skipped because hive-cli up failed"
fi

finish
