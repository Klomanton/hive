#!/usr/bin/env bash
# Soak run: 2 hours (or --fast: 300 s), 8 sessions with fake-pi, memory per spec §13.
#
# Starts a private `hived` in a temporary sandbox, creates fake-pi sessions over the
# JSONL unix-socket protocol, keeps prompting them so they produce events, polls
# `state.snapshot` for completions/errors and samples the daemon RSS from /proc.
# See docs/plan-v1.1.md T27 and docs/spec-v1.md §13/§15.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO_ROOT=$(pwd -P)

usage() {
    cat <<'EOF'
usage: scripts/soak.sh [options]

Run a soak test against a real hived with fake-pi: creates sessions, keeps
prompting them until the deadline and checks that the daemon stays responsive
and its peak RSS stays within the spec §13 limit (300 MB).

options:
  -h, --help         show this help and exit
      --fast         short local run: 300 seconds (5 minutes), T27 acceptance
      --seconds N    custom duration in seconds (default: 7200, 2 hours)
      --sessions N   number of concurrent sessions (default: 8)
      --scenario NAME  fake-pi scenario from crates/hive-testkit/fixtures/scenarios
                       (default: slow_stream; alternative: basic_run)

environment:
  HIVE_SOAK_NO_BUILD=1   do not run cargo build; require existing binaries
  HIVE_BIN_DIR=<dir>     directory containing hived, hive-cli and fake-pi
                         (default: ${CARGO_TARGET_DIR:-target}/debug)
  CARGO_TARGET_DIR=<dir> cargo target directory used to locate debug binaries

requirements:
  bash and python3. python3 speaks the JSONL unix-socket IPC to hived because
  hive-cli has no command for creating sessions.

defaults: 7200 seconds (2 hours), 8 sessions, scenario slow_stream, RSS <= 300 MB.
summary: prints duration, sessions, completed runs, events observed, peak RSS
and failures; exits 0 only when there are no failures and peak RSS <= 300 MB.
EOF
}

SECONDS_ARG=7200
SESSIONS_ARG=8
SCENARIO="slow_stream"

while [ "$#" -gt 0 ]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --fast)
            SECONDS_ARG=300
            ;;
        --seconds)
            if [ "$#" -lt 2 ]; then
                echo "soak: --seconds needs a value (seconds)" >&2
                exit 2
            fi
            SECONDS_ARG="$2"
            shift
            ;;
        --sessions)
            if [ "$#" -lt 2 ]; then
                echo "soak: --sessions needs a value (count)" >&2
                exit 2
            fi
            SESSIONS_ARG="$2"
            shift
            ;;
        --scenario)
            if [ "$#" -lt 2 ]; then
                echo "soak: --scenario needs a name" >&2
                exit 2
            fi
            SCENARIO="$2"
            shift
            ;;
        *)
            echo "soak: unknown option \`$1\`" >&2
            echo "soak: try \`scripts/soak.sh --help\`" >&2
            exit 2
            ;;
    esac
    shift
done

if ! [[ "$SECONDS_ARG" =~ ^[1-9][0-9]*$ ]]; then
    echo "soak: --seconds expects a positive integer, got \`$SECONDS_ARG\`" >&2
    exit 2
fi
if ! [[ "$SESSIONS_ARG" =~ ^[1-9][0-9]*$ ]]; then
    echo "soak: --sessions expects a positive integer, got \`$SESSIONS_ARG\`" >&2
    exit 2
fi
if ! [[ "$SCENARIO" =~ ^[A-Za-z0-9][A-Za-z0-9_-]*$ ]]; then
    echo "soak: --scenario expects a scenario name, got \`$SCENARIO\`" >&2
    exit 2
fi
SCENARIO_FILE="$REPO_ROOT/crates/hive-testkit/fixtures/scenarios/$SCENARIO.json"
if [ ! -f "$SCENARIO_FILE" ]; then
    echo "soak: unknown scenario \`$SCENARIO\` (no $SCENARIO_FILE)" >&2
    exit 2
fi

if ! command -v python3 >/dev/null 2>&1; then
    echo "soak: python3 is required for the JSONL socket driver" >&2
    exit 1
fi

if [ "${HIVE_SOAK_NO_BUILD:-0}" != "1" ] && [ -z "${HIVE_BIN_DIR:-}" ]; then
    echo "== building hived, hive-cli and fake-pi =="
    cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi
fi

if [ -n "${HIVE_BIN_DIR:-}" ]; then
    BIN_DIR="$HIVE_BIN_DIR"
else
    BIN_DIR="${CARGO_TARGET_DIR:-target}/debug"
fi
if [ ! -d "$BIN_DIR" ]; then
    echo "soak: binary directory not found: $BIN_DIR" >&2
    echo "soak: build with: cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi" >&2
    exit 1
fi
BIN_DIR=$(cd "$BIN_DIR" && pwd -P)
HIVED_BIN="$BIN_DIR/hived"
HIVE_CLI="$BIN_DIR/hive-cli"
FAKE_PI_BIN="$BIN_DIR/fake-pi"
for binary in "$HIVED_BIN" "$HIVE_CLI" "$FAKE_PI_BIN"; do
    if [ ! -x "$binary" ]; then
        echo "soak: missing executable $binary" >&2
        echo "soak: build with: cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi" >&2
        exit 1
    fi
done

SANDBOX=$(mktemp -d "${TMPDIR:-/tmp}/hive-soak.XXXXXX")
HIVED_PID=""
cleanup() {
    local code=$?
    trap - EXIT
    set +e
    if [ -n "$HIVED_PID" ] && kill -0 "$HIVED_PID" 2>/dev/null; then
        kill "$HIVED_PID" 2>/dev/null
        local i=0
        while [ "$i" -lt 20 ] && kill -0 "$HIVED_PID" 2>/dev/null; do
            sleep 0.1
            i=$((i + 1))
        done
        if kill -0 "$HIVED_PID" 2>/dev/null; then
            kill -9 "$HIVED_PID" 2>/dev/null
        fi
        wait "$HIVED_PID" 2>/dev/null
    fi
    if [ -n "${SANDBOX:-}" ] && [ -d "$SANDBOX" ]; then
        rm -rf "$SANDBOX"
    fi
    exit "$code"
}
trap cleanup EXIT

RUN_DIR="$SANDBOX/run"
SOCKET="$RUN_DIR/hived.sock"
DB_FILE="$SANDBOX/data/hive.db"
PROJECT_DIR="$SANDBOX/project"
METRICS_FILE="$SANDBOX/metrics.env"
CONFIG_FILE="$SANDBOX/config/config.toml"

mkdir -p \
    "$SANDBOX/config" \
    "$SANDBOX/data" \
    "$SANDBOX/state" \
    "$RUN_DIR" \
    "$PROJECT_DIR" \
    "$SANDBOX/home/.config" \
    "$SANDBOX/home/.local/share" \
    "$SANDBOX/home/.local/state/hive" \
    "$SANDBOX/home/.cache"

{
    printf '[general]\n'
    printf 'max_concurrent_sessions = %s\n' "$SESSIONS_ARG"
    printf 'default_model = "fake/model"\n'
    printf 'default_thinking = "high"\n'
    printf '\n[pi]\n'
    printf 'binary = "%s"\n' "$FAKE_PI_BIN"
    printf 'extra_args = ["--scenario", "%s"]\n' "$SCENARIO_FILE"
    printf '\n[notifications]\n'
    printf 'enabled = false\n'
    printf '\n[bar]\n'
    printf 'status_file = "%s"\n' "$SANDBOX/state/status.json"
} >"$CONFIG_FILE"

export HIVE_CONFIG_DIR="$SANDBOX/config"
export HIVE_DATA_DIR="$SANDBOX/data"
export HIVE_STATE_DIR="$SANDBOX/state"
export HIVE_RUNTIME_DIR="$RUN_DIR"
export HOME="$SANDBOX/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_STATE_HOME="$HOME/.local/state"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_RUNTIME_DIR="$RUN_DIR"
export FAKE_PI_SESSION_FILE="$SANDBOX/data/fake-pi-session.jsonl"

"$HIVED_BIN" --socket "$SOCKET" --db "$DB_FILE" >"$SANDBOX/hived.out" 2>&1 &
HIVED_PID=$!

dump_logs() {
    if [ -s "$SANDBOX/hived.out" ]; then
        echo "---- hived output (tail) ----" >&2
        tail -n 30 "$SANDBOX/hived.out" >&2 || true
    fi
    if [ -f "$SANDBOX/data/logs/hived.log" ]; then
        echo "---- hived log (tail) ----" >&2
        tail -n 30 "$SANDBOX/data/logs/hived.log" >&2 || true
    fi
}

READY=0
attempt=0
while [ "$attempt" -lt 100 ]; do
    if ! kill -0 "$HIVED_PID" 2>/dev/null; then
        break
    fi
    if [ -S "$SOCKET" ] && "$HIVE_CLI" status --json >"$SANDBOX/status.json" 2>"$SANDBOX/status.err"; then
        READY=1
        break
    fi
    sleep 0.1
    attempt=$((attempt + 1))
done
if [ "$READY" -ne 1 ]; then
    echo "soak: daemon did not become ready (socket $SOCKET)" >&2
    if [ -s "$SANDBOX/status.err" ]; then
        echo "---- hive-cli status stderr ----" >&2
        cat "$SANDBOX/status.err" >&2 || true
    fi
    dump_logs
    exit 1
fi
echo "soak: daemon ready (socket $SOCKET, scenario=$SCENARIO, sessions=$SESSIONS_ARG, seconds=$SECONDS_ARG)"

set +e
python3 - "$SOCKET" "$PROJECT_DIR" "$SESSIONS_ARG" "$SECONDS_ARG" "$HIVED_PID" "$METRICS_FILE" <<'PY'
import json
import os
import socket
import sys
import time

SOCKET_PATH, PROJECT_DIR, SESSIONS_ARG, SECONDS_ARG, HIVED_PID_ARG, METRICS_PATH = sys.argv[1:7]
sessions_requested = int(SESSIONS_ARG)
requested_seconds = int(SECONDS_ARG)
hived_pid = int(HIVED_PID_ARG)
# crates/hive-ipc/src/wire.rs PROTOCOL_VERSION
PROTOCOL_VERSION = 1
PROTOCOL_MAJOR = 1
LOOP_INTERVAL = 1.0
REQUEST_TIMEOUT = 5.0
CREATE_TIMEOUT = 10.0

failures = []
completed_runs = 0
events_observed = 0
peak_rss_kb = 0
responses = 0


class Client:
    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(REQUEST_TIMEOUT)
        self.sock.connect(path)
        self.buffer = b""
        self.next_id = 0

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass

    def _read_line(self):
        while b"\n" not in self.buffer:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ConnectionError("daemon closed the connection")
            self.buffer += chunk
        line, self.buffer = self.buffer.split(b"\n", 1)
        return line

    def request(self, method, params=None, timeout=REQUEST_TIMEOUT):
        self.next_id += 1
        request_id = "soak-%d" % self.next_id
        body = {"id": request_id, "method": method}
        if params is not None:
            body["params"] = params
        payload = json.dumps(body, separators=(",", ":")).encode("utf-8") + b"\n"
        self.sock.settimeout(timeout)
        self.sock.sendall(payload)
        line = self._read_line()
        response = json.loads(line.decode("utf-8"))
        error = response.get("error")
        if error is not None:
            if isinstance(error, dict):
                code = error.get("code", "error")
                message = error.get("message") or json.dumps(error)
                raise RuntimeError("%s: %s" % (code, message))
            raise RuntimeError(str(error))
        return response.get("result")


def process_alive(pid):
    try:
        with open("/proc/%d/stat" % pid, "r", encoding="utf-8") as handle:
            stat = handle.read()
    except OSError:
        return False
    close = stat.rfind(")")
    if close == -1:
        return False
    fields = stat[close + 2:].split()
    if not fields:
        return False
    return fields[0] not in ("Z", "X", "x")


def read_rss_kb(pid):
    try:
        with open("/proc/%d/status" % pid, "r", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("VmRSS:"):
                    parts = line.split()
                    if len(parts) >= 2:
                        return int(parts[1])
    except (OSError, ValueError):
        return None
    return None


def fail(message):
    failures.append(message)
    print("soak: failure: %s" % message, file=sys.stderr, flush=True)


def write_metrics(duration):
    metrics = {
        "requested_seconds": requested_seconds,
        "duration_seconds": "%.1f" % duration,
        "sessions": sessions_requested,
        "completed_runs": completed_runs,
        "events_observed": events_observed,
        "peak_rss_kb": peak_rss_kb,
        "responses": responses,
        "failures": len(failures),
        "failure_messages": " | ".join(failures),
    }
    tmp_path = METRICS_PATH + ".tmp"
    with open(tmp_path, "w", encoding="utf-8") as handle:
        for key, value in metrics.items():
            text = str(value).replace("\n", " ").replace("\r", " ")
            handle.write("%s=%s\n" % (key, text))
    os.replace(tmp_path, METRICS_PATH)


client = None
script_start = time.monotonic()
loop_start = None
last_progress = script_start

try:
    client = Client(SOCKET_PATH)
    hello = client.request(
        "hello",
        {"client": "soak.sh", "version": "0.1.0", "protocol": PROTOCOL_VERSION},
        REQUEST_TIMEOUT,
    )
    if not isinstance(hello, dict) or hello.get("protocol") != PROTOCOL_MAJOR:
        fail("unexpected hello result: %r" % (hello,))
    responses += 1

    rss = read_rss_kb(hived_pid)
    if rss is not None:
        peak_rss_kb = max(peak_rss_kb, rss)

    sessions = []
    if not failures:
        for index in range(sessions_requested):
            if not process_alive(hived_pid):
                fail("hived exited before creating all sessions")
                break
            try:
                created = client.request(
                    "sessions.create",
                    {
                        "project": PROJECT_DIR,
                        "model": "fake/model",
                        "thinking": "high",
                        "name": "soak-%d" % (index + 1),
                        "initial_prompt": "soak",
                    },
                    CREATE_TIMEOUT,
                )
                responses += 1
            except Exception as exc:
                fail("sessions.create failed for session %d: %s" % (index + 1, exc))
                break
            session_id = created.get("id") if isinstance(created, dict) else None
            if not session_id:
                fail("sessions.create returned no id: %r" % (created,))
                break
            sessions.append(session_id)
        print(
            "soak: created %d/%d sessions" % (len(sessions), sessions_requested),
            file=sys.stderr,
            flush=True,
        )

    if not failures:
        in_flight = set(sessions)
        loop_start = time.monotonic()
        deadline = loop_start + requested_seconds
        last_progress = loop_start
        stop = False
        while time.monotonic() < deadline and not stop:
            if not process_alive(hived_pid):
                fail("hived exited during soak")
                break
            rss = read_rss_kb(hived_pid)
            if rss is not None:
                peak_rss_kb = max(peak_rss_kb, rss)
            elif not process_alive(hived_pid):
                fail("hived exited during soak")
                break

            try:
                snapshot = client.request("state.snapshot", {}, REQUEST_TIMEOUT)
                responses += 1
            except Exception as exc:
                fail("daemon unresponsive: state.snapshot failed: %s" % exc)
                break
            if not isinstance(snapshot, dict):
                fail("state.snapshot returned %r" % (snapshot,))
                break
            seq = snapshot.get("seq")
            if isinstance(seq, int) and seq > events_observed:
                events_observed = seq
            raw_sessions = snapshot.get("sessions")
            if not isinstance(raw_sessions, list):
                fail("state.snapshot has no sessions list")
                break
            by_id = {}
            for entry in raw_sessions:
                if isinstance(entry, dict) and entry.get("id"):
                    by_id[entry["id"]] = entry

            for session_id in sessions:
                entry = by_id.get(session_id)
                if entry is None:
                    fail("session %s disappeared from state.snapshot" % session_id)
                    stop = True
                    break
                state = entry.get("state", "unknown")
                if state in ("error", "interrupted", "stopped"):
                    reason = entry.get("last_error") or "no reason reported"
                    fail("session %s entered %s state: %s" % (session_id, state, reason))
                    stop = True
                    break
                if state == "done" and session_id in in_flight:
                    in_flight.discard(session_id)
                    completed_runs += 1
            if stop:
                break

            for session_id in sessions:
                entry = by_id.get(session_id)
                state = entry.get("state") if entry else None
                if state in ("done", "idle") and session_id not in in_flight:
                    try:
                        client.request(
                            "sessions.prompt",
                            {"session_id": session_id, "text": "soak continue"},
                            REQUEST_TIMEOUT,
                        )
                        responses += 1
                        in_flight.add(session_id)
                    except Exception as exc:
                        fail("sessions.prompt failed for session %s: %s" % (session_id, exc))
                        stop = True
                        break
            if stop:
                break

            now = time.monotonic()
            if now - last_progress >= 60.0:
                elapsed = now - loop_start
                print(
                    "soak: %.0fs elapsed, completed_runs=%d, peak_rss=%.1f MB"
                    % (elapsed, completed_runs, peak_rss_kb / 1024.0),
                    file=sys.stderr,
                    flush=True,
                )
                last_progress = now
            remaining = deadline - time.monotonic()
            if remaining > 0:
                time.sleep(min(LOOP_INTERVAL, remaining))
except Exception as exc:
    fail("soak driver error: %s: %s" % (type(exc).__name__, exc))
finally:
    if client is not None:
        rss = read_rss_kb(hived_pid)
        if rss is not None and process_alive(hived_pid):
            peak_rss_kb = max(peak_rss_kb, rss)
        client.close()
    duration = time.monotonic() - (loop_start if loop_start is not None else script_start)
    write_metrics(duration)

sys.exit(0 if not failures else 1)
PY
PY_STATUS=$?
set -e

EXTRA_FAILURE_COUNT=0
EXTRA_FAILURE_TEXT=""
add_extra_failure() {
    EXTRA_FAILURE_COUNT=$((EXTRA_FAILURE_COUNT + 1))
    if [ -n "$EXTRA_FAILURE_TEXT" ]; then
        EXTRA_FAILURE_TEXT="$EXTRA_FAILURE_TEXT | $1"
    else
        EXTRA_FAILURE_TEXT="$1"
    fi
}

if kill -0 "$HIVED_PID" 2>/dev/null; then
    if [ -S "$SOCKET" ]; then
        if ! "$HIVE_CLI" down >"$SANDBOX/down.out" 2>&1; then
            down_message=$(tr '\n' ' ' <"$SANDBOX/down.out" | cut -c1-200)
            add_extra_failure "hive-cli down failed: $down_message"
        fi
    fi
    wait_attempt=0
    while [ "$wait_attempt" -lt 100 ] && kill -0 "$HIVED_PID" 2>/dev/null; do
        sleep 0.1
        wait_attempt=$((wait_attempt + 1))
    done
    if kill -0 "$HIVED_PID" 2>/dev/null; then
        echo "soak: hived did not exit after shutdown; killing" >&2
        kill "$HIVED_PID" 2>/dev/null || true
        sleep 0.2
        if kill -0 "$HIVED_PID" 2>/dev/null; then
            kill -9 "$HIVED_PID" 2>/dev/null || true
        fi
        add_extra_failure "hived did not exit after daemon.shutdown"
    fi
    wait "$HIVED_PID" 2>/dev/null || true
else
    wait "$HIVED_PID" 2>/dev/null || true
fi

DURATION="0.0"
SESSIONS_METRIC="$SESSIONS_ARG"
COMPLETED_RUNS=0
EVENTS_OBSERVED=0
PEAK_RSS_KB=0
FAILURES_COUNT=0
FAILURE_MESSAGES=""
if [ -f "$METRICS_FILE" ]; then
    while IFS='=' read -r key value || [ -n "$key" ]; do
        case "$key" in
            duration_seconds) DURATION="$value" ;;
            sessions) SESSIONS_METRIC="$value" ;;
            completed_runs) COMPLETED_RUNS="$value" ;;
            events_observed) EVENTS_OBSERVED="$value" ;;
            peak_rss_kb) PEAK_RSS_KB="$value" ;;
            failures) FAILURES_COUNT="$value" ;;
            failure_messages) FAILURE_MESSAGES="$value" ;;
        esac
    done <"$METRICS_FILE"
else
    add_extra_failure "soak driver did not write metrics"
fi

case "$COMPLETED_RUNS" in ''|*[!0-9]*) COMPLETED_RUNS=0 ;; esac
case "$EVENTS_OBSERVED" in ''|*[!0-9]*) EVENTS_OBSERVED=0 ;; esac
case "$PEAK_RSS_KB" in ''|*[!0-9]*) PEAK_RSS_KB=0 ;; esac
case "$FAILURES_COUNT" in ''|*[!0-9]*) FAILURES_COUNT=0 ;; esac
if [ -z "$DURATION" ]; then
    DURATION="0.0"
fi

if [ "$PY_STATUS" -ne 0 ] && [ "$FAILURES_COUNT" -eq 0 ] && [ "$EXTRA_FAILURE_COUNT" -eq 0 ]; then
    add_extra_failure "soak driver exited with status $PY_STATUS"
fi

RSS_LIMIT_MB=300
RSS_LIMIT_KB=$((RSS_LIMIT_MB * 1024))
PEAK_RSS_MB=$(awk -v kb="$PEAK_RSS_KB" 'BEGIN { printf "%.1f", kb / 1024.0 }')
if [ "$PEAK_RSS_KB" -le 0 ]; then
    add_extra_failure "no RSS samples collected from hived"
fi
if [ "$PEAK_RSS_KB" -gt "$RSS_LIMIT_KB" ]; then
    add_extra_failure "peak RSS ${PEAK_RSS_MB} MB exceeds ${RSS_LIMIT_MB} MB limit"
fi

TOTAL_FAILURES=$((FAILURES_COUNT + EXTRA_FAILURE_COUNT))
ALL_FAILURE_TEXT="$FAILURE_MESSAGES"
if [ -n "$EXTRA_FAILURE_TEXT" ]; then
    if [ -n "$ALL_FAILURE_TEXT" ]; then
        ALL_FAILURE_TEXT="$ALL_FAILURE_TEXT | $EXTRA_FAILURE_TEXT"
    else
        ALL_FAILURE_TEXT="$EXTRA_FAILURE_TEXT"
    fi
fi

echo
echo "==== soak summary ===="
echo "scenario: $SCENARIO ($SCENARIO_FILE)"
echo "duration: ${DURATION}s (requested ${SECONDS_ARG}s)"
echo "sessions: ${SESSIONS_METRIC} (requested ${SESSIONS_ARG})"
echo "completed runs: $COMPLETED_RUNS"
echo "events observed: $EVENTS_OBSERVED"
echo "peak RSS: ${PEAK_RSS_MB} MB (limit ${RSS_LIMIT_MB} MB)"
echo "failures: $TOTAL_FAILURES"
if [ -n "$ALL_FAILURE_TEXT" ]; then
    echo "failure details: $ALL_FAILURE_TEXT"
fi

if [ "$TOTAL_FAILURES" -eq 0 ] && [ "$PEAK_RSS_KB" -gt 0 ] && [ "$PEAK_RSS_KB" -le "$RSS_LIMIT_KB" ] && [ "$PY_STATUS" -eq 0 ]; then
    echo "RESULT: PASS - soak passed (${DURATION}s, ${SESSIONS_METRIC} sessions, ${COMPLETED_RUNS} completed runs, peak RSS ${PEAK_RSS_MB} MB <= ${RSS_LIMIT_MB} MB)"
    exit 0
fi

if [ -z "$ALL_FAILURE_TEXT" ]; then
    ALL_FAILURE_TEXT="see summary above"
fi
echo "RESULT: FAIL - soak failed (${TOTAL_FAILURES} failure(s)): $ALL_FAILURE_TEXT"
dump_logs
exit 1
