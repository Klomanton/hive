#!/usr/bin/env bash
# Automated v1 demo scenario (spec §17.1): install sanity, project, session,
# agent question, stop, history/resume, demo module action, pipeline, shell, bar.
#
# Every phase runs in its own hermetic temp sandbox (HIVE_* + HOME + XDG_*)
# against a real hived, hive-cli and fake-pi. The IPC setup/assertions use an
# embedded python3 JSONL unix-socket client (hive-cli has no create/abort/answer
# commands). Pipeline and terminal checks run the existing focused cargo tests.
# GUI window interactions (Iced window, desktop notifications, Omarchy bar
# rendering) remain a manual check in README/demo: this script is headless.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO_ROOT=$(pwd -P)
ORIG_HOME="${HOME:-}"

usage() {
    cat <<'EOF'
usage: scripts/demo-scenario.sh [options]

Run the v1.0 demo scenario end-to-end in hermetic temporary sandboxes with
fake-pi and print a PASS/FAIL line per step plus a final `RESULT: PASS|FAIL`.

phases (spec §17.1, §3 UC-1..UC-9):
  1. install/binaries sanity: `hived --version` and `hive-cli --version`
     print 0.1.0; `hive-cli doctor --json` in a fresh sandbox reports
     ok=true with 0 failed checks
  2. daemon + project + session (UC-1/UC-2, scenario basic_run):
     projects.add, sessions.create, sessions.created event,
     session.state reaching done, session.message assistant text,
     sessions.messages, `hive-cli sessions --json`, `hive-cli status --json`
     showing the daemon running, sessions.close
  3. bar/status (UC-8/§11): status.json in the sandbox state dir with
     daemon.pid, numeric counts (running/waiting/error/queued) and the
     session; `hive-cli focus <session_id>` writes the focus file
  4. agent question (UC-4, scenario ask_user): session.ui_request and
     waiting_user, sessions.ui_response with the confirm answer shape,
     session returns to running and settles to done
  5. stop (UC-2, scenario slow_stream): wait for running, sessions.abort,
     session.state stopped
  6. history and resume (UC-7, scenario session_history): sessions.close,
     sessions.list keeps the history row, sessions.resume brings it back
     idle with the messages reloaded and no duplicate row
  7. demo module item -> action (UC-5): modules.list includes demo,
     modules.items returns 20 items, modules.item returns 3 actions,
     modules.act dry_run=true returns a preview/audit proposed without
     performing it, modules.act dry_run=false is done with an audit row,
     and demo-error fails gracefully
  8. pipeline (UC-6): focused cargo tests
     `cargo test -q -p hive-pi --test pipeline_inside`,
     `cargo test -q -p hive-daemon --test orchestrator` and
     `cargo test -q -p hive-ui --test pipeline_view`
  9. shell tab (UC-9): `cargo test -q -p hive-term --test terminal
     echo_pwd_prints_project_path`
 10. shutdown: daemons stopped with hive-cli down (daemon.shutdown), final
     summary and `RESULT: PASS|FAIL`

options:
  -h, --help           show this help and exit
      --skip-cargo-tests
                       skip the cargo verification steps 8-9 (fast run)

environment:
  HIVE_DEMO_NO_BUILD=1   do not run cargo build; require existing binaries
  HIVE_BIN_DIR=<dir>     directory containing hived, hive-cli and fake-pi
                         (default: ${CARGO_TARGET_DIR:-target}/debug)
  CARGO_TARGET_DIR=<dir> cargo target directory used to locate debug binaries

requirements:
  bash, python3 and cargo (cargo only for phases 8-9 and the initial build).
  No jq is needed. Each phase uses its own sandbox (HIVE_* and HOME/XDG_* in
  a temporary directory); the cleanup trap kills leftover daemons and removes
  the temp directory; nothing is written outside the sandbox.

scenarios: fake-pi fixtures basic_run, ask_user, slow_stream, session_history.
note: GUI window interactions (Iced window, desktop notifications, Omarchy bar
rendering) remain a manual check (README/demo) because this script is headless.
The final line is `RESULT: PASS` (exit 0) or `RESULT: FAIL` (exit 1).
EOF
}

SKIP_CARGO_TESTS=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --skip-cargo-tests)
            SKIP_CARGO_TESTS=1
            ;;
        *)
            echo "demo-scenario: unknown option \`$1\`" >&2
            echo "demo-scenario: try \`scripts/demo-scenario.sh --help\`" >&2
            exit 2
            ;;
    esac
    shift
done

if ! command -v python3 >/dev/null 2>&1; then
    echo "demo-scenario: python3 is required for the JSONL socket client" >&2
    exit 1
fi

if [ "${HIVE_DEMO_NO_BUILD:-0}" != "1" ] && [ -z "${HIVE_BIN_DIR:-}" ]; then
    echo "== building hived, hive-cli and fake-pi =="
    cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi
fi

if [ -n "${HIVE_BIN_DIR:-}" ]; then
    BIN_DIR="$HIVE_BIN_DIR"
else
    BIN_DIR="${CARGO_TARGET_DIR:-target}/debug"
fi
if [ ! -d "$BIN_DIR" ]; then
    echo "demo-scenario: binary directory not found: $BIN_DIR" >&2
    echo "demo-scenario: build with: cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi" >&2
    exit 1
fi
BIN_DIR=$(cd "$BIN_DIR" && pwd -P)
HIVED_BIN="$BIN_DIR/hived"
HIVE_CLI="$BIN_DIR/hive-cli"
FAKE_PI_BIN="$BIN_DIR/fake-pi"
for binary in "$HIVED_BIN" "$HIVE_CLI" "$FAKE_PI_BIN"; do
    if [ ! -x "$binary" ]; then
        echo "demo-scenario: missing executable $binary" >&2
        echo "demo-scenario: build with: cargo build -p hive-daemon -p hive-cli -p hive-testkit --bin hived --bin hive-cli --bin fake-pi" >&2
        exit 1
    fi
done

SANDBOX_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/hive-demo.XXXXXX")
PASS_COUNT=0
FAIL_COUNT=0
SKIP_COUNT=0
DAEMON_PID=""
DAEMON_PIDS=()
CURRENT_PHASE_ROOT=""
CURRENT_SOCKET=""
CURRENT_DB=""
CURRENT_PROJECT=""
CURRENT_CONFIG=""
DEMO_CLIENT="$SANDBOX_ROOT/demo_client.py"

step_pass() {
    PASS_COUNT=$((PASS_COUNT + 1))
    echo "PASS: $*"
}

step_fail() {
    FAIL_COUNT=$((FAIL_COUNT + 1))
    echo "FAIL: $*"
}

step_skip() {
    SKIP_COUNT=$((SKIP_COUNT + 1))
    echo "SKIP: $*"
}

kill_daemon_pid() {
    local pid="$1"
    [ -n "$pid" ] || return 0
    if ! kill -0 "$pid" 2>/dev/null; then
        return 0
    fi
    local cmdline=""
    if [ -r "/proc/$pid/cmdline" ]; then
        cmdline=$(tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null || true)
    fi
    if [ -n "$cmdline" ] && ! printf '%s\n' "$cmdline" | grep -Fq "hived"; then
        return 0
    fi
    kill "$pid" 2>/dev/null || true
    local i=0
    while [ "$i" -lt 30 ] && kill -0 "$pid" 2>/dev/null; do
        sleep 0.1
        i=$((i + 1))
    done
    if kill -0 "$pid" 2>/dev/null; then
        kill -9 "$pid" 2>/dev/null || true
    fi
    wait "$pid" 2>/dev/null || true
}

cleanup() {
    local code=$?
    trap - EXIT
    set +e
    if [ -n "${DAEMON_PID:-}" ]; then
        kill_daemon_pid "$DAEMON_PID"
    fi
    if [ "${#DAEMON_PIDS[@]}" -gt 0 ]; then
        for pid in "${DAEMON_PIDS[@]}"; do
            if [ -n "$pid" ] && [ "$pid" != "${DAEMON_PID:-}" ]; then
                kill_daemon_pid "$pid"
            fi
        done
    fi
    if [ -n "${SANDBOX_ROOT:-}" ] && [ -d "$SANDBOX_ROOT" ]; then
        rm -rf "$SANDBOX_ROOT"
    fi
    exit "$code"
}
trap cleanup EXIT

create_sandbox() {
    local name="$1"
    local root="$SANDBOX_ROOT/$name"
    mkdir -p \
        "$root/config" \
        "$root/data" \
        "$root/state" \
        "$root/run" \
        "$root/project" \
        "$root/home/.config" \
        "$root/home/.local/share" \
        "$root/home/.local/state/hive" \
        "$root/home/.cache"
    CURRENT_PHASE_ROOT="$root"
    CURRENT_PROJECT="$root/project"
    CURRENT_SOCKET="$root/run/hived.sock"
    CURRENT_DB="$root/data/hive.db"
    CURRENT_CONFIG="$root/config/config.toml"
    export HIVE_CONFIG_DIR="$root/config"
    export HIVE_DATA_DIR="$root/data"
    export HIVE_STATE_DIR="$root/state"
    export HIVE_RUNTIME_DIR="$root/run"
    export HOME="$root/home"
    export XDG_CONFIG_HOME="$HOME/.config"
    export XDG_DATA_HOME="$HOME/.local/share"
    export XDG_STATE_HOME="$HOME/.local/state"
    export XDG_CACHE_HOME="$HOME/.cache"
    export XDG_RUNTIME_DIR="$root/run"
    export FAKE_PI_SESSION_FILE="$root/data/fake-pi-session.jsonl"
}

write_config() {
    local scenario="$1"
    local scenario_file="$REPO_ROOT/crates/hive-testkit/fixtures/scenarios/$scenario.json"
    if [ ! -f "$scenario_file" ]; then
        echo "demo-scenario: unknown scenario \`$scenario\` (no $scenario_file)" >&2
        return 1
    fi
    {
        printf '[general]\n'
        printf 'max_concurrent_sessions = 3\n'
        printf 'default_model = "fake/model"\n'
        printf 'default_thinking = "high"\n'
        printf '\n[pi]\n'
        printf 'binary = "%s"\n' "$FAKE_PI_BIN"
        printf 'extra_args = ["--scenario", "%s"]\n' "$scenario_file"
        printf '\n[notifications]\n'
        printf 'enabled = false\n'
        printf '\n[bar]\n'
        printf 'status_file = "%s"\n' "$CURRENT_PHASE_ROOT/state/status.json"
    } >"$CURRENT_CONFIG"
}

dump_daemon_logs() {
    if [ -n "${CURRENT_PHASE_ROOT:-}" ] && [ -s "$CURRENT_PHASE_ROOT/hived.out" ]; then
        echo "---- hived output (tail) ----" >&2
        tail -n 20 "$CURRENT_PHASE_ROOT/hived.out" >&2 || true
    fi
    if [ -n "${HIVE_DATA_DIR:-}" ] && [ -s "$HIVE_DATA_DIR/logs/hived.log" ]; then
        echo "---- hived log (tail) ----" >&2
        tail -n 20 "$HIVE_DATA_DIR/logs/hived.log" >&2 || true
    fi
}

start_daemon() {
    local label="$1"
    if [ ! -f "$CURRENT_CONFIG" ]; then
        echo "demo-scenario: $label sandbox config missing" >&2
        return 1
    fi
    "$HIVED_BIN" --socket "$CURRENT_SOCKET" --db "$CURRENT_DB" >"$CURRENT_PHASE_ROOT/hived.out" 2>&1 &
    DAEMON_PID=$!
    DAEMON_PIDS+=("$DAEMON_PID")
    local attempt=0
    while [ "$attempt" -lt 100 ]; do
        if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
            echo "demo-scenario: $label hived exited before becoming ready" >&2
            dump_daemon_logs
            return 1
        fi
        if [ -S "$CURRENT_SOCKET" ] && "$HIVE_CLI" status --json >"$CURRENT_PHASE_ROOT/status.json" 2>"$CURRENT_PHASE_ROOT/status.err"; then
            return 0
        fi
        sleep 0.1
        attempt=$((attempt + 1))
    done
    echo "demo-scenario: $label daemon did not become ready (socket $CURRENT_SOCKET)" >&2
    if [ -s "$CURRENT_PHASE_ROOT/status.err" ]; then
        tail -n 10 "$CURRENT_PHASE_ROOT/status.err" >&2 || true
    fi
    dump_daemon_logs
    return 1
}

stop_daemon() {
    local pid="${DAEMON_PID:-}"
    if [ -z "$pid" ]; then
        return 0
    fi
    if kill -0 "$pid" 2>/dev/null; then
        if [ -S "$CURRENT_SOCKET" ]; then
            "$HIVE_CLI" down >"$CURRENT_PHASE_ROOT/down.out" 2>&1 || true
        fi
        local i=0
        while [ "$i" -lt 100 ] && kill -0 "$pid" 2>/dev/null; do
            sleep 0.1
            i=$((i + 1))
        done
        if kill -0 "$pid" 2>/dev/null; then
            kill "$pid" 2>/dev/null || true
            sleep 0.2
            if kill -0 "$pid" 2>/dev/null; then
                kill -9 "$pid" 2>/dev/null || true
            fi
            wait "$pid" 2>/dev/null || true
            DAEMON_PID=""
            return 1
        fi
    fi
    wait "$pid" 2>/dev/null || true
    DAEMON_PID=""
    return 0
}

run_python_phase() {
    local label="$1"
    shift
    local out="$CURRENT_PHASE_ROOT/python-$label.out"
    local before=$FAIL_COUNT
    python3 "$DEMO_CLIENT" "$label" "$@" >"$out" 2>&1
    local rc=$?
    if [ -f "$out" ]; then
        cat "$out"
        while IFS= read -r line; do
            case "$line" in
                PASS:*) PASS_COUNT=$((PASS_COUNT + 1)) ;;
                FAIL:*) FAIL_COUNT=$((FAIL_COUNT + 1)) ;;
            esac
        done <"$out"
    fi
    if [ "$rc" -ne 0 ] && [ "$FAIL_COUNT" -eq "$before" ]; then
        step_fail "$label exited with status $rc"
    fi
    return "$rc"
}

run_cargo_check() {
    local label="$1"
    shift
    if [ "$SKIP_CARGO_TESTS" = 1 ]; then
        step_skip "$label (--skip-cargo-tests)"
        return 0
    fi
    local log="$CURRENT_PHASE_ROOT/cargo-test.log"
    env \
        -u HIVE_CONFIG_DIR -u HIVE_DATA_DIR -u HIVE_STATE_DIR -u HIVE_RUNTIME_DIR \
        -u FAKE_PI_SESSION_FILE \
        -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_STATE_HOME -u XDG_CACHE_HOME -u XDG_RUNTIME_DIR \
        HOME="$ORIG_HOME" \
        "$@" >"$log" 2>&1
    local rc=$?
    if [ "$rc" -eq 0 ]; then
        step_pass "$label ($*)"
    else
        step_fail "$label failed with status $rc ($*)"
        tail -n 20 "$log" | sed 's/^/  | /' >&2 || true
    fi
    return "$rc"
}

# ---------------------------------------------------------------------------
# Embedded python3 JSONL unix-socket client and phase drivers.
# ---------------------------------------------------------------------------
cat >"$DEMO_CLIENT" <<'PY'
import json
import os
import socket
import sqlite3
import sys
import time

PROTOCOL_VERSION = 1
REQUEST_TIMEOUT = 5.0
WAIT_TIMEOUT = 8.0
failures = 0


def check(condition, ok_message, fail_message=None):
    global failures
    if condition:
        print("PASS: %s" % ok_message, flush=True)
        return True
    failures += 1
    print("FAIL: %s" % (fail_message or ok_message), flush=True)
    return False


def finish():
    sys.exit(0 if failures == 0 else 1)


class Client:
    def __init__(self, path, prefix="demo"):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(REQUEST_TIMEOUT)
        self.sock.connect(path)
        self.buffer = b""
        self.next_id = 0
        self.pending_events = []
        self.prefix = prefix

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

    def _read_message(self):
        while True:
            line = self._read_line()
            if line.strip():
                return json.loads(line.decode("utf-8"))

    def request(self, method, params=None, timeout=REQUEST_TIMEOUT):
        self.next_id += 1
        request_id = "%s-%d" % (self.prefix, self.next_id)
        body = {"id": request_id, "method": method}
        if params is not None:
            body["params"] = params
        payload = json.dumps(body, separators=(",", ":")).encode("utf-8") + b"\n"
        self.sock.settimeout(timeout)
        self.sock.sendall(payload)
        while True:
            message = self._read_message()
            if isinstance(message, dict) and message.get("id") == request_id:
                error = message.get("error")
                if error is not None:
                    if isinstance(error, dict):
                        code = error.get("code", "error")
                        text = error.get("message") or json.dumps(error)
                        raise RuntimeError("%s: %s" % (code, text))
                    raise RuntimeError(str(error))
                return message.get("result")
            if isinstance(message, dict) and "event" in message:
                self.pending_events.append(message)

    def hello(self):
        return self.request(
            "hello",
            {
                "client": "demo-scenario.sh",
                "version": "0.1.0",
                "protocol": PROTOCOL_VERSION,
            },
        )

    def subscribe(self):
        return self.request("events.subscribe", {})

    def read_event(self, timeout=WAIT_TIMEOUT):
        if self.pending_events:
            return self.pending_events.pop(0)
        self.sock.settimeout(timeout)
        while True:
            message = self._read_message()
            if isinstance(message, dict) and "event" in message:
                return message


def message_text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for block in content:
            if isinstance(block, dict) and block.get("type") == "text":
                text = block.get("text")
                if isinstance(text, str):
                    parts.append(text)
        return "".join(parts)
    return ""


def items_array(value):
    if isinstance(value, list):
        return value
    if isinstance(value, dict) and isinstance(value.get("items"), list):
        return value["items"]
    return None


def action_result(value):
    if isinstance(value, dict):
        nested = value.get("result")
        if isinstance(nested, dict):
            return nested
    return value if isinstance(value, dict) else {}


def snapshot_session(client, session_id):
    snapshot = client.request("state.snapshot", {})
    sessions = snapshot.get("sessions") if isinstance(snapshot, dict) else None
    if isinstance(sessions, list):
        for item in sessions:
            if isinstance(item, dict) and item.get("id") == session_id:
                return item, snapshot
    return None, snapshot


def wait_for_state(client, session_id, expected, timeout=WAIT_TIMEOUT):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        item, _snapshot = snapshot_session(client, session_id)
        if item is not None:
            last = item.get("state")
            if last == expected:
                return item
        time.sleep(0.02)
    return None if last != expected else item


def write_session_id(path, session_id):
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(session_id + "\n")


def audit_status(db_path, audit_id):
    connection = sqlite3.connect(db_path)
    try:
        row = connection.execute(
            "SELECT status FROM module_actions WHERE id = ?", (audit_id,)
        ).fetchone()
        return row[0] if row else None
    finally:
        connection.close()


def phase2(socket_path, project_dir, session_file):
    events = Client(socket_path, prefix="demo-events")
    control = Client(socket_path, prefix="demo-control")
    try:
        events.hello()
        events.subscribe()
        control.hello()

        added = control.request("projects.add", {"path": project_dir})
        check(
            isinstance(added, dict)
            and added.get("path") == project_dir
            and added.get("valid") is True,
            "projects.add registered the project (%s, valid=true)" % project_dir,
            "projects.add returned unexpected project: %r" % (added,),
        )
        projects = control.request("projects.list", {})
        check(
            isinstance(projects, list)
            and any(
                isinstance(project, dict) and project.get("path") == project_dir
                for project in projects
            ),
            "projects.list contains the added project",
            "projects.list missing project: %r" % (projects,),
        )

        created = control.request(
            "sessions.create",
            {
                "project": project_dir,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "Say hello",
            },
        )
        session_id = created.get("id") if isinstance(created, dict) else None
        if not session_id:
            check(False, "sessions.create returned a session id", "sessions.create returned %r" % (created,))
            return 1
        write_session_id(session_file, session_id)
        check(True, "sessions.create returned session id %s" % session_id)

        saw_created = False
        saw_running = False
        saw_done = False
        assistant_text = ""
        deadline = time.monotonic() + WAIT_TIMEOUT
        while time.monotonic() < deadline and not saw_done:
            remaining = max(0.05, deadline - time.monotonic())
            try:
                event = events.read_event(timeout=remaining)
            except (socket.timeout, TimeoutError):
                break
            name = event.get("event")
            data = event.get("data") or {}
            if name == "sessions.created":
                session = data.get("session") if isinstance(data, dict) else None
                if isinstance(session, dict) and session.get("id") == session_id:
                    saw_created = True
            elif name == "session.state" and isinstance(data, dict) and data.get("session_id") == session_id:
                state = data.get("state")
                if state == "running":
                    saw_running = True
                if state == "done":
                    saw_done = True
            elif name == "session.message" and isinstance(data, dict) and data.get("session_id") == session_id:
                message = data.get("message") or {}
                if isinstance(message, dict):
                    text = message_text(message.get("content"))
                    if text:
                        assistant_text = text
        check(saw_created, "sessions.created event received for the session")
        check(saw_running, "session.state event reached running")
        check(saw_done, "session.state event reached done")
        check(
            "Hello, world" in assistant_text,
            "session.message delivered assistant text 'Hello, world'",
            "session.message assistant text was %r" % (assistant_text,),
        )

        messages = control.request("sessions.messages", {"session_id": session_id})
        message_list = messages.get("messages") if isinstance(messages, dict) else None
        check(
            isinstance(message_list, list),
            "sessions.messages returned a messages array (%d entries)"
            % (len(message_list) if isinstance(message_list, list) else 0),
            "sessions.messages returned %r" % (messages,),
        )

        closed = control.request(
            "sessions.close", {"session_id": session_id, "kill_process": False}
        )
        check(closed == {}, "sessions.close closed the session cleanly", "sessions.close returned %r" % (closed,))
    finally:
        control.close()
        events.close()
    return 0 if failures == 0 else 1


def phase3(socket_path, project_dir, session_file, status_file, daemon_pid_arg):
    control = Client(socket_path, prefix="demo-bar")
    try:
        control.hello()
        created = control.request(
            "sessions.create",
            {
                "project": project_dir,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "Bar status",
            },
        )
        session_id = created.get("id") if isinstance(created, dict) else None
        if not session_id:
            check(False, "sessions.create returned a session id", "sessions.create returned %r" % (created,))
            return 1
        write_session_id(session_file, session_id)
        item = wait_for_state(control, session_id, "done")
        check(item is not None, "session reached done for bar status")

        deadline = time.monotonic() + WAIT_TIMEOUT
        status = None
        last_problem = "status.json not written yet"
        while time.monotonic() < deadline:
            try:
                with open(status_file, "r", encoding="utf-8") as handle:
                    raw = handle.read()
                if raw.strip():
                    candidate = json.loads(raw)
                    status = candidate
                    daemon = candidate.get("daemon") if isinstance(candidate, dict) else None
                    sessions = candidate.get("sessions") if isinstance(candidate, dict) else None
                    has_session = isinstance(sessions, list) and any(
                        isinstance(session, dict)
                        and session.get("id") == session_id
                        and session.get("state") == "done"
                        for session in sessions
                    )
                    if (
                        isinstance(daemon, dict)
                        and isinstance(daemon.get("pid"), int)
                        and has_session
                    ):
                        break
            except (OSError, ValueError) as exc:
                last_problem = str(exc)
            time.sleep(0.05)

        check(
            isinstance(status, dict),
            "status.json exists and is valid JSON at %s" % status_file,
            "status.json missing/invalid: %s" % last_problem,
        )
        if not isinstance(status, dict):
            return 1
        daemon = status.get("daemon") if isinstance(status.get("daemon"), dict) else {}
        check(
            daemon.get("pid") == int(daemon_pid_arg),
            "status.json daemon.pid matches the running hived (%s)" % daemon_pid_arg,
            "status.json daemon.pid=%r expected %s" % (daemon.get("pid"), daemon_pid_arg),
        )
        counts = status.get("counts") if isinstance(status.get("counts"), dict) else {}
        numeric_counts = all(
            isinstance(counts.get(key), int) and not isinstance(counts.get(key), bool)
            for key in ("running", "waiting", "error", "queued")
        )
        check(
            numeric_counts,
            "status.json counts has numeric running/waiting/error/queued",
            "status.json counts = %r" % (counts,),
        )
        sessions = status.get("sessions") if isinstance(status.get("sessions"), list) else []
        found = any(
            isinstance(session, dict)
            and session.get("id") == session_id
            and session.get("state") == "done"
            for session in sessions
        )
        check(
            found,
            "status.json sessions includes the session in state done",
            "status.json sessions missing %s: %r" % (session_id, sessions),
        )
    finally:
        control.close()
    return 0 if failures == 0 else 1


def phase4(socket_path, project_dir, session_file):
    events = Client(socket_path, prefix="demo-ui-events")
    control = Client(socket_path, prefix="demo-ui-control")
    try:
        events.hello()
        events.subscribe()
        control.hello()
        created = control.request(
            "sessions.create",
            {
                "project": project_dir,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "Go",
            },
        )
        session_id = created.get("id") if isinstance(created, dict) else None
        if not session_id:
            check(False, "sessions.create returned a session id", "sessions.create returned %r" % (created,))
            return 1
        write_session_id(session_file, session_id)

        saw_waiting = False
        request = None
        deadline = time.monotonic() + WAIT_TIMEOUT
        while time.monotonic() < deadline and request is None:
            remaining = max(0.05, deadline - time.monotonic())
            try:
                event = events.read_event(timeout=remaining)
            except (socket.timeout, TimeoutError):
                break
            name = event.get("event")
            data = event.get("data") or {}
            if not isinstance(data, dict) or data.get("session_id") != session_id:
                continue
            if name == "session.state" and data.get("state") == "waiting_user":
                saw_waiting = True
            if name == "session.ui_request":
                candidate = data.get("request")
                if isinstance(candidate, dict):
                    request = candidate
        check(saw_waiting, "session.state reached waiting_user")
        check(
            isinstance(request, dict)
            and request.get("id") == "ui-1"
            and request.get("method") == "confirm",
            "session.ui_request received (confirm ui-1)",
            "session.ui_request was %r" % (request,),
        )
        if not isinstance(request, dict) or request.get("id") != "ui-1":
            return 1

        answered = control.request(
            "sessions.ui_response",
            {
                "session_id": session_id,
                "request_id": "ui-1",
                "answer": {"confirmed": False},
            },
        )
        check(answered == {}, "sessions.ui_response accepted confirm answer")

        saw_running_again = False
        saw_done = False
        deadline = time.monotonic() + WAIT_TIMEOUT
        while time.monotonic() < deadline and not saw_done:
            remaining = max(0.05, deadline - time.monotonic())
            try:
                event = events.read_event(timeout=remaining)
            except (socket.timeout, TimeoutError):
                break
            if event.get("event") != "session.state":
                continue
            data = event.get("data") or {}
            if not isinstance(data, dict) or data.get("session_id") != session_id:
                continue
            state = data.get("state")
            if state == "running":
                saw_running_again = True
            if state == "done":
                saw_done = True
        check(saw_running_again, "session returned to running after the answer")
        check(saw_done, "session settled to done after the answer")

        listed = control.request("sessions.list", {"project": project_dir})
        row = None
        if isinstance(listed, list):
            row = next(
                (
                    item
                    for item in listed
                    if isinstance(item, dict) and item.get("id") == session_id
                ),
                None,
            )
        check(
            row is not None and row.get("state") == "done",
            "sessions.list reports the answered session as done",
            "sessions.list row = %r" % (row,),
        )
    finally:
        control.close()
        events.close()
    return 0 if failures == 0 else 1


def phase5(socket_path, project_dir):
    events = Client(socket_path, prefix="demo-stop-events")
    control = Client(socket_path, prefix="demo-stop-control")
    try:
        events.hello()
        events.subscribe()
        control.hello()
        created = control.request(
            "sessions.create",
            {
                "project": project_dir,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "Stream slowly",
            },
        )
        session_id = created.get("id") if isinstance(created, dict) else None
        if not session_id:
            check(False, "sessions.create returned a session id", "sessions.create returned %r" % (created,))
            return 1

        saw_running = False
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline and not saw_running:
            remaining = max(0.05, deadline - time.monotonic())
            try:
                event = events.read_event(timeout=remaining)
            except (socket.timeout, TimeoutError):
                break
            if event.get("event") != "session.state":
                continue
            data = event.get("data") or {}
            if (
                isinstance(data, dict)
                and data.get("session_id") == session_id
                and data.get("state") == "running"
            ):
                saw_running = True
        check(saw_running, "session.state reached running before stop")
        if not saw_running:
            return 1

        aborted = control.request("sessions.abort", {"session_id": session_id})
        check(aborted == {}, "sessions.abort accepted for the running session")

        item, _snapshot = snapshot_session(control, session_id)
        check(
            item is not None and item.get("state") == "stopped",
            "session state is stopped right after sessions.abort",
            "session state after abort = %r" % (item.get("state") if isinstance(item, dict) else item,),
        )

        saw_stopped_event = False
        deadline = time.monotonic() + 2.0
        while time.monotonic() < deadline and not saw_stopped_event:
            remaining = max(0.05, deadline - time.monotonic())
            try:
                event = events.read_event(timeout=remaining)
            except (socket.timeout, TimeoutError):
                break
            if event.get("event") != "session.state":
                continue
            data = event.get("data") or {}
            if (
                isinstance(data, dict)
                and data.get("session_id") == session_id
                and data.get("state") == "stopped"
            ):
                saw_stopped_event = True
        check(saw_stopped_event, "session.state stopped event observed after abort")
    finally:
        control.close()
        events.close()
    return 0 if failures == 0 else 1


def phase6(socket_path, project_dir, session_file):
    control = Client(socket_path, prefix="demo-resume")
    try:
        control.hello()
        created = control.request(
            "sessions.create",
            {
                "project": project_dir,
                "model": "fake/model",
                "thinking": "high",
                "initial_prompt": "Hello",
            },
        )
        session_id = created.get("id") if isinstance(created, dict) else None
        if not session_id:
            check(False, "sessions.create returned a session id", "sessions.create returned %r" % (created,))
            return 1
        write_session_id(session_file, session_id)

        item = wait_for_state(control, session_id, "done")
        check(item is not None, "history session reached done")

        messages = control.request("sessions.messages", {"session_id": session_id})
        loaded = messages.get("messages") if isinstance(messages, dict) else None
        check(
            isinstance(loaded, list) and len(loaded) == 2,
            "sessions.messages loaded 2 history messages",
            "sessions.messages returned %r" % (messages,),
        )
        if isinstance(loaded, list) and len(loaded) == 2:
            assistant = loaded[1].get("content") if isinstance(loaded[1], dict) else None
            check(
                message_text(assistant) == "Hi there",
                "history messages contain the assistant reply 'Hi there'",
                "history messages = %r" % (loaded,),
            )

        closed = control.request(
            "sessions.close", {"session_id": session_id, "kill_process": False}
        )
        check(closed == {}, "sessions.close kept the history row")

        listed = control.request("sessions.list", {})
        rows = listed if isinstance(listed, list) else []
        matching = [
            row
            for row in rows
            if isinstance(row, dict) and row.get("id") == session_id
        ]
        check(
            len(matching) == 1 and matching[0].get("state") == "done",
            "sessions.list still lists the closed session in history",
            "sessions.list = %r" % (listed,),
        )

        resumed = control.request("sessions.resume", {"session_id": session_id})
        check(
            isinstance(resumed, dict) and resumed.get("id") == session_id,
            "sessions.resume returned the same session",
            "sessions.resume returned %r" % (resumed,),
        )
        resumed_item = wait_for_state(control, session_id, "idle")
        check(resumed_item is not None, "resumed session reached idle")

        listed = control.request("sessions.list", {})
        rows = listed if isinstance(listed, list) else []
        matching = [
            row
            for row in rows
            if isinstance(row, dict) and row.get("id") == session_id
        ]
        check(
            len(rows) == 1 and len(matching) == 1,
            "resume did not duplicate the history row",
            "sessions.list after resume = %r" % (listed,),
        )
        messages = control.request("sessions.messages", {"session_id": session_id})
        reloaded = messages.get("messages") if isinstance(messages, dict) else None
        check(
            reloaded == loaded,
            "sessions.messages reloaded the history after resume",
            "messages after resume = %r" % (messages,),
        )
    finally:
        control.close()
    return 0 if failures == 0 else 1


def phase7(socket_path, project_dir, db_path):
    control = Client(socket_path, prefix="demo-modules")
    try:
        control.hello()
        modules = control.request("modules.list", {})
        module_list = modules if isinstance(modules, list) else []
        demo = next(
            (
                module
                for module in module_list
                if isinstance(module, dict) and module.get("id") == "demo"
            ),
            None,
        )
        check(
            isinstance(demo, dict)
            and demo.get("version") == "1.0.0"
            and demo.get("enabled") is True,
            "modules.list includes the enabled demo module (version 1.0.0)",
            "modules.list = %r" % (modules,),
        )

        fetched = control.request("modules.items", {"module": "demo"})
        items = items_array(fetched)
        check(
            isinstance(items, list) and len(items) == 20,
            "modules.items returns 20 demo items",
            "modules.items returned %d items" % (len(items) if isinstance(items, list) else -1),
        )
        if isinstance(items, list):
            item_ids = {
                item.get("id") for item in items if isinstance(item, dict)
            }
            check(
                "demo-1" in item_ids and "demo-error" in item_ids,
                "demo items include demo-1 and demo-error",
                "demo item ids = %r" % (sorted(item_ids),),
            )

        detail = control.request("modules.item", {"module": "demo", "id": "demo-1"})
        actions = detail.get("actions") if isinstance(detail, dict) else None
        action_ids = {
            action.get("id")
            for action in actions
            if isinstance(action, dict)
        } if isinstance(actions, list) else set()
        check(
            isinstance(detail, dict)
            and isinstance(detail.get("item"), dict)
            and detail["item"].get("id") == "demo-1"
            and isinstance(detail.get("description"), str)
            and bool(detail.get("description")),
            "modules.item describes demo-1",
            "modules.item demo-1 = %r" % (detail,),
        )
        check(
            isinstance(actions, list)
            and len(actions) == 3
            and {"status.in_progress", "status.review", "comment"} <= action_ids,
            "modules.item demo-1 exposes 3 actions (status.in_progress, status.review, comment)",
            "demo-1 actions = %r" % (actions,),
        )

        dry_run = control.request(
            "modules.act",
            {
                "module": "demo",
                "id": "demo-1",
                "action": "status.in_progress",
                "payload": {"item_id": "demo-1"},
                "dry_run": True,
            },
        )
        dry_result = action_result(dry_run)
        check(
            isinstance(dry_run, dict) and dry_run.get("status") == "proposed",
            "modules.act dry_run=true returns a proposed preview, not a done action",
            "dry-run response = %r" % (dry_run,),
        )
        check(
            dry_result.get("dryRun") is True and dry_result.get("payloadPreview") is not None,
            "modules.act dry_run=true returns dryRun=true and payloadPreview",
            "dry-run result = %r" % (dry_result,),
        )
        dry_audit_id = dry_run.get("audit_id") if isinstance(dry_run, dict) else None
        check(
            isinstance(dry_audit_id, int)
            and audit_status(db_path, dry_audit_id) == "proposed",
            "modules.act dry_run=true records a proposed audit row (not done)",
            "dry-run audit_id=%r status=%r"
            % (
                dry_audit_id,
                audit_status(db_path, dry_audit_id)
                if isinstance(dry_audit_id, int)
                else None,
            ),
        )

        acted = control.request(
            "modules.act",
            {
                "module": "demo",
                "id": "demo-1",
                "action": "status.in_progress",
                "payload": {"item_id": "demo-1"},
                "dry_run": False,
            },
        )
        acted_result = action_result(acted)
        check(
            isinstance(acted, dict) and acted.get("status") == "done",
            "modules.act dry_run=false status.in_progress succeeds (done)",
            "action response = %r" % (acted,),
        )
        check(
            acted_result.get("dryRun") is False,
            "modules.act dry_run=false result reports dryRun=false",
            "action result = %r" % (acted_result,),
        )
        audit_id = acted.get("audit_id") if isinstance(acted, dict) else None
        check(
            isinstance(audit_id, int) and audit_status(db_path, audit_id) == "done",
            "modules.act dry_run=false has a done module_actions audit row",
            "audit_id=%r status=%r"
            % (
                audit_id,
                audit_status(db_path, audit_id) if isinstance(audit_id, int) else None,
            ),
        )

        after = control.request("modules.item", {"module": "demo", "id": "demo-1"})
        after_state = (
            after.get("item", {}).get("state") if isinstance(after, dict) else None
        )
        check(
            after_state == "in_progress",
            "demo-1 item state changed to in_progress after the confirmed action",
            "demo-1 state after action = %r" % (after_state,),
        )

        failed = control.request(
            "modules.act",
            {
                "module": "demo",
                "id": "demo-error",
                "action": "status.in_progress",
                "payload": {"item_id": "demo-error"},
                "dry_run": False,
            },
        )
        failed_result = action_result(failed)
        failed_ok = False
        if isinstance(failed, dict):
            if failed.get("status") == "failed" or failed.get("error"):
                failed_ok = True
        check(
            failed_ok,
            "modules.act on demo-error fails gracefully without hurting the daemon",
            "demo-error action response = %r" % (failed,),
        )
        failed_audit_id = failed.get("audit_id") if isinstance(failed, dict) else None
        check(
            isinstance(failed_audit_id, int)
            and audit_status(db_path, failed_audit_id) == "failed",
            "demo-error action recorded a failed audit row",
            "demo-error audit_id=%r status=%r"
            % (
                failed_audit_id,
                audit_status(db_path, failed_audit_id)
                if isinstance(failed_audit_id, int)
                else None,
            ),
        )
        snapshot = control.request("state.snapshot", {})
        check(
            isinstance(snapshot, dict) and snapshot.get("daemon_version") == "0.1.0",
            "daemon still answers state.snapshot after module failure",
            "state.snapshot = %r" % (snapshot,),
        )
    finally:
        control.close()
    return 0 if failures == 0 else 1


def check_doctor(json_path):
    try:
        with open(json_path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except Exception as exc:
        check(False, "hive-cli doctor --json output is valid JSON", "invalid JSON: %s" % exc)
        return 1
    checks = data.get("checks") if isinstance(data, dict) else None
    summary = data.get("summary") if isinstance(data, dict) else None
    failed = []
    if isinstance(checks, list):
        failed = [
            item.get("name")
            for item in checks
            if isinstance(item, dict) and item.get("status") == "fail"
        ]
    summary_fail = summary.get("fail") if isinstance(summary, dict) else None
    check(
        isinstance(data, dict)
        and data.get("ok") is True
        and summary_fail == 0
        and not failed,
        "hive-cli doctor --json in a fresh sandbox reports ok=true with 0 failed checks",
        "doctor: ok=%r summary.fail=%r failed=%r"
        % (
            data.get("ok") if isinstance(data, dict) else None,
            summary_fail,
            failed,
        ),
    )
    return 0 if failures == 0 else 1


def check_sessions(json_path, session_id):
    try:
        with open(json_path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except Exception as exc:
        check(False, "hive-cli sessions --json output is valid JSON", "invalid JSON: %s" % exc)
        return 1
    rows = data if isinstance(data, list) else None
    check(
        rows is not None,
        "hive-cli sessions --json returns a session list",
        "hive-cli sessions --json = %r" % (data,),
    )
    if rows is None:
        return 1
    row = next(
        (
            item
            for item in rows
            if isinstance(item, dict) and item.get("id") == session_id
        ),
        None,
    )
    check(
        row is not None,
        "hive-cli sessions --json lists the created session %s" % session_id,
        "session %s missing from hive-cli sessions --json: %r" % (session_id, data),
    )
    if row is not None:
        check(
            row.get("state") == "done",
            "hive-cli sessions --json shows the closed session state done",
            "hive-cli sessions --json state = %r" % (row.get("state"),),
        )
    return 0 if failures == 0 else 1


def check_cli_status(json_path):
    try:
        with open(json_path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except Exception as exc:
        check(False, "hive-cli status --json output is valid JSON", "invalid JSON: %s" % exc)
        return 1
    daemon = data.get("daemon") if isinstance(data, dict) else None
    sessions = data.get("sessions") if isinstance(data, dict) else None
    check(
        isinstance(daemon, dict)
        and daemon.get("running") is True
        and daemon.get("version") == "0.1.0",
        "hive-cli status --json shows the daemon running with version 0.1.0",
        "hive-cli status --json daemon = %r" % (daemon,),
    )
    check(
        isinstance(sessions, dict)
        and isinstance(sessions.get("total"), int)
        and sessions.get("total", 0) >= 1,
        "hive-cli status --json reports at least one session",
        "hive-cli status --json sessions = %r" % (sessions,),
    )
    return 0 if failures == 0 else 1


DISPATCH = {
    "phase2": phase2,
    "phase3": phase3,
    "phase4": phase4,
    "phase5": phase5,
    "phase6": phase6,
    "phase7": phase7,
    "check_doctor": check_doctor,
    "check_sessions": check_sessions,
    "check_cli_status": check_cli_status,
}


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in DISPATCH:
        print("FAIL: unknown demo driver mode: %r" % (sys.argv[1:2],))
        return 1
    mode = sys.argv[1]
    args = sys.argv[2:]
    try:
        return DISPATCH[mode](*args)
    except Exception as exc:
        print("FAIL: demo driver %s error: %s: %s" % (mode, type(exc).__name__, exc))
        return 1


if __name__ == "__main__":
    sys.exit(main())
PY

# ---------------------------------------------------------------------------
# Phases
# ---------------------------------------------------------------------------

phase_1() {
    echo
    echo "== Phase 1: install/binaries sanity =="
    local version
    if version=$("$HIVED_BIN" --version 2>&1) && [ "$version" = "hived 0.1.0" ]; then
        step_pass "hived --version prints hived 0.1.0"
    else
        step_fail "hived --version: expected 'hived 0.1.0', got '${version:-}'"
    fi
    if version=$("$HIVE_CLI" --version 2>&1) && [ "$version" = "hive-cli 0.1.0" ]; then
        step_pass "hive-cli --version prints hive-cli 0.1.0"
    else
        step_fail "hive-cli --version: expected 'hive-cli 0.1.0', got '${version:-}'"
    fi

    create_sandbox p1-install
    write_config basic_run || {
        step_fail "cannot write sandbox config for install sanity"
        return 1
    }
    local doctor_rc=0
    if "$HIVE_CLI" doctor --json >"$CURRENT_PHASE_ROOT/doctor.json" 2>"$CURRENT_PHASE_ROOT/doctor.err"; then
        doctor_rc=0
    else
        doctor_rc=$?
    fi
    if [ "$doctor_rc" -ne 0 ]; then
        step_fail "hive-cli doctor --json exited with status $doctor_rc"
    fi
    if [ -s "$CURRENT_PHASE_ROOT/doctor.json" ]; then
        run_python_phase check_doctor "$CURRENT_PHASE_ROOT/doctor.json" || true
    else
        local detail
        detail=$(tr '\n' ' ' <"$CURRENT_PHASE_ROOT/doctor.err" 2>/dev/null || true)
        step_fail "hive-cli doctor --json produced no JSON: ${detail:-no output}"
    fi
    return 0
}

phase_2() {
    echo
    echo "== Phase 2: daemon + project + session (UC-1/UC-2, basic_run) =="
    create_sandbox p2-session
    write_config basic_run || {
        step_fail "cannot write sandbox config for session phase"
        return 1
    }
    if ! start_daemon "phase 2"; then
        step_fail "phase 2 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase2 "$CURRENT_SOCKET" "$CURRENT_PROJECT" "$CURRENT_PHASE_ROOT/session_id"; then
        stop_daemon || true
        return 1
    fi
    local session_id=""
    if [ -f "$CURRENT_PHASE_ROOT/session_id" ]; then
        session_id=$(tr -d '\n' <"$CURRENT_PHASE_ROOT/session_id")
    fi
    if [ -z "$session_id" ]; then
        step_fail "phase 2 did not record a session id for hive-cli checks"
    else
        local sessions_rc=0
        if "$HIVE_CLI" sessions --json >"$CURRENT_PHASE_ROOT/cli_sessions.json" 2>"$CURRENT_PHASE_ROOT/cli_sessions.err"; then
            sessions_rc=0
        else
            sessions_rc=$?
        fi
        if [ "$sessions_rc" -ne 0 ]; then
            step_fail "hive-cli sessions --json exited with status $sessions_rc"
        fi
        if [ -s "$CURRENT_PHASE_ROOT/cli_sessions.json" ]; then
            run_python_phase check_sessions "$CURRENT_PHASE_ROOT/cli_sessions.json" "$session_id" || true
        else
            step_fail "hive-cli sessions --json produced no output"
        fi
    fi
    local status_rc=0
    if "$HIVE_CLI" status --json >"$CURRENT_PHASE_ROOT/cli_status.json" 2>"$CURRENT_PHASE_ROOT/cli_status.err"; then
        status_rc=0
    else
        status_rc=$?
    fi
    if [ "$status_rc" -ne 0 ]; then
        step_fail "hive-cli status --json exited with status $status_rc"
    fi
    if [ -s "$CURRENT_PHASE_ROOT/cli_status.json" ]; then
        run_python_phase check_cli_status "$CURRENT_PHASE_ROOT/cli_status.json" || true
    else
        step_fail "hive-cli status --json produced no output"
    fi
    if ! stop_daemon; then
        step_fail "phase 2 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_3() {
    echo
    echo "== Phase 3: bar/status.json and focus (UC-8, §11) =="
    create_sandbox p3-bar
    write_config basic_run || {
        step_fail "cannot write sandbox config for bar phase"
        return 1
    }
    if ! start_daemon "phase 3"; then
        step_fail "phase 3 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase3 "$CURRENT_SOCKET" "$CURRENT_PROJECT" "$CURRENT_PHASE_ROOT/session_id" "$CURRENT_PHASE_ROOT/state/status.json" "$DAEMON_PID"; then
        stop_daemon || true
        return 1
    fi
    local session_id=""
    if [ -f "$CURRENT_PHASE_ROOT/session_id" ]; then
        session_id=$(tr -d '\n' <"$CURRENT_PHASE_ROOT/session_id")
    fi
    if [ -z "$session_id" ]; then
        step_fail "phase 3 did not record a session id for hive-cli focus"
    else
        local focus_rc=0
        if "$HIVE_CLI" focus "$session_id" >"$CURRENT_PHASE_ROOT/focus.out" 2>"$CURRENT_PHASE_ROOT/focus.err"; then
            focus_rc=0
        else
            focus_rc=$?
        fi
        if [ "$focus_rc" -eq 0 ]; then
            step_pass "hive-cli focus $session_id exited 0"
        else
            step_fail "hive-cli focus exited with status $focus_rc: $(tr '\n' ' ' <"$CURRENT_PHASE_ROOT/focus.err" 2>/dev/null || true)"
        fi
        local focus_file="$CURRENT_PHASE_ROOT/state/focus"
        if [ -f "$focus_file" ] && [ "$(tr -d '\n' <"$focus_file")" = "$session_id" ]; then
            step_pass "hive-cli focus wrote the focus file with the session id"
        else
            step_fail "focus file $focus_file missing or does not contain $session_id"
        fi
    fi
    if ! stop_daemon; then
        step_fail "phase 3 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_4() {
    echo
    echo "== Phase 4: agent question (UC-4, ask_user) =="
    create_sandbox p4-question
    write_config ask_user || {
        step_fail "cannot write sandbox config for agent question phase"
        return 1
    }
    if ! start_daemon "phase 4"; then
        step_fail "phase 4 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase4 "$CURRENT_SOCKET" "$CURRENT_PROJECT" "$CURRENT_PHASE_ROOT/session_id"; then
        stop_daemon || true
        return 1
    fi
    if ! stop_daemon; then
        step_fail "phase 4 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_5() {
    echo
    echo "== Phase 5: stop running session (UC-2, slow_stream) =="
    create_sandbox p5-stop
    write_config slow_stream || {
        step_fail "cannot write sandbox config for stop phase"
        return 1
    }
    if ! start_daemon "phase 5"; then
        step_fail "phase 5 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase5 "$CURRENT_SOCKET" "$CURRENT_PROJECT"; then
        stop_daemon || true
        return 1
    fi
    if ! stop_daemon; then
        step_fail "phase 5 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_6() {
    echo
    echo "== Phase 6: history and resume (UC-7, session_history) =="
    create_sandbox p6-history
    write_config session_history || {
        step_fail "cannot write sandbox config for history phase"
        return 1
    }
    if ! start_daemon "phase 6"; then
        step_fail "phase 6 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase6 "$CURRENT_SOCKET" "$CURRENT_PROJECT" "$CURRENT_PHASE_ROOT/session_id"; then
        stop_daemon || true
        return 1
    fi
    if ! stop_daemon; then
        step_fail "phase 6 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_7() {
    echo
    echo "== Phase 7: demo module item -> action (UC-5) =="
    create_sandbox p7-modules
    write_config basic_run || {
        step_fail "cannot write sandbox config for module phase"
        return 1
    }
    if ! start_daemon "phase 7"; then
        step_fail "phase 7 daemon did not start"
        stop_daemon || true
        return 1
    fi
    if ! run_python_phase phase7 "$CURRENT_SOCKET" "$CURRENT_PROJECT" "$CURRENT_DB"; then
        stop_daemon || true
        return 1
    fi
    if ! stop_daemon; then
        step_fail "phase 7 daemon did not stop cleanly via hive-cli down"
    fi
    return 0
}

phase_8() {
    echo
    echo "== Phase 8: pipeline (UC-6) =="
    create_sandbox p8-pipeline
    run_cargo_check "pipeline inside pi (hive-pi pipeline_inside)" \
        cargo test -q -p hive-pi --test pipeline_inside || true
    run_cargo_check "pipeline orchestration (hive-daemon orchestrator)" \
        cargo test -q -p hive-daemon --test orchestrator || true
    run_cargo_check "pipeline UI view (hive-ui pipeline_view)" \
        cargo test -q -p hive-ui --test pipeline_view || true
    return 0
}

phase_9() {
    echo
    echo "== Phase 9: shell tab (UC-9) =="
    create_sandbox p9-shell
    run_cargo_check "shell tab terminal echo_pwd_prints_project_path" \
        cargo test -q -p hive-term --test terminal echo_pwd_prints_project_path || true
    return 0
}

phase_10() {
    echo
    echo "== Phase 10: shutdown =="
    if [ -n "${DAEMON_PID:-}" ]; then
        if stop_daemon; then
            step_pass "remaining daemon stopped via hive-cli down (daemon.shutdown)"
        else
            step_fail "remaining daemon did not stop cleanly"
        fi
    else
        step_pass "all daemons stopped via hive-cli down (daemon.shutdown) during phases"
    fi
    local alive=0
    local pid
    for pid in "${DAEMON_PIDS[@]:-}"; do
        if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
            alive=$((alive + 1))
        fi
    done
    if [ "$alive" -eq 0 ]; then
        step_pass "no leftover hived processes from this run"
    else
        step_fail "$alive hived process(es) from this run are still alive"
    fi
    return 0
}

run_phase_step() {
    local fn="$1"
    local before=$FAIL_COUNT
    local rc=0
    set +e
    "$fn"
    rc=$?
    if [ -n "${DAEMON_PID:-}" ]; then
        if ! stop_daemon; then
            step_fail "$fn left a daemon that did not stop cleanly"
        fi
    fi
    set -e
    if [ "$rc" -ne 0 ] && [ "$FAIL_COUNT" -eq "$before" ]; then
        step_fail "$fn aborted with status $rc"
    fi
}

run_phase_step phase_1
run_phase_step phase_2
run_phase_step phase_3
run_phase_step phase_4
run_phase_step phase_5
run_phase_step phase_6
run_phase_step phase_7
run_phase_step phase_8
run_phase_step phase_9
run_phase_step phase_10

echo
echo "==== demo scenario summary ===="
echo "steps: $((PASS_COUNT + FAIL_COUNT + SKIP_COUNT)) (passed: $PASS_COUNT, failed: $FAIL_COUNT, skipped: $SKIP_COUNT)"
echo "note: GUI window interactions (Iced window, desktop notifications, Omarchy bar rendering) remain a manual check (README/demo); this script is headless."
if [ "$FAIL_COUNT" -eq 0 ]; then
    echo "RESULT: PASS"
    exit 0
fi
echo "RESULT: FAIL (${FAIL_COUNT} failed step(s))"
exit 1
