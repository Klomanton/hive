# hive external module protocol

Reference specification for authors of external source modules (trackers such as Nexus or
Trello). An external module is a separate executable launched by `hived` that talks to the daemon
over stdin/stdout. The daemon side is the `ExternalModule` adapter in
`crates/hive-daemon/src/modules/external.rs`; the decision is recorded in
[ADR 0017](adr/0017-external-module-processes.md), and the module contract it mirrors is
spec §9 (`Module` in `hive-mod-api`).

## 1. Transport

- **Framing:** UTF-8 JSON, one JSON object per line (`\n` terminated), in both directions.
- **Module -> daemon:** the module writes responses, notifications and the `hello` handshake to
  `stdout`. Nothing else may be written to stdout (no banners, no debug prints): a stray line is
  ignored or fails the handshake.
- **Daemon -> module:** the daemon writes requests to the module's `stdin`, one JSON line each,
  and closes stdin when the process is stopped.
- **Logs:** `stderr` is free-form. The daemon inherits it (it is not part of the protocol), so a
  module may log diagnostics there.
- **Process lifetime:** the process is started lazily on the first call that needs it (a
  `modules.list` health probe, fetch, describe, action, configure), not at daemon startup. It runs
  in its own process group; on timeout, crash or connection drop the whole group is killed and the
  child is reaped, and the next call starts a fresh process and repeats the handshake.

## 2. Message shapes

Request (daemon -> module):

```json
{"id": 1, "method": "fetch", "params": {"filter": {"query": null, "group": null}}}
```

- `id` is a positive integer, incremented per request on that process; the module must echo it.
- `method` is one of the methods in §4.
- `params` is always a JSON object (possibly `{}`).

Response (module -> daemon):

```json
{"id": 1, "result": {"items": [], "truncated": false}}
```

```json
{"id": 1, "error": {"code": "not_found", "message": "item e-9 not found"}}
```

- A response carries either `result` or `error`, never both.
- `error.code` is one of the codes in §5; `error.message` is human-readable and shown in the UI
  and `last_error`.
- Notifications (messages without a request `id`, or with an `id` that does not match the pending
  request) are allowed; the daemon ignores them while waiting for a response. The only
  notification defined today is the `hello` handshake.
- Responses whose `id` does not match the pending request, invalid JSON lines and blank lines are
  ignored during a call.

## 3. Handshake

Immediately after start, before answering any request, the module sends the `hello` notification
(no `id`):

```json
{
  "method": "hello",
  "params": {
    "apiVersion": 1,
    "id": "echo",
    "version": "1.2.3",
    "displayName": "Echo",
    "capabilities": {"items": true, "actions": true, "refresh": false}
  }
}
```

The daemon validates the handshake within the call's single deadline (3 s minus the 200 ms
adapter margin, i.e. ~2.8 s):

| Field | Rule |
|---|---|
| `apiVersion` | Required number; must equal `1` (the daemon's `EXTERNAL_API_VERSION`). Any other value is a mismatch: the daemon kills the process and reports `module `<id>` speaks incompatible api_version <N>, daemon expects 1`. |
| `id` | Required string; must match the configured id (the `<id>` in `[modules.external.<id>]`). A different id is rejected with both ids in the message. |
| `version` | Required semver string (`hive_mod_api::is_valid_semver`); invalid values are rejected with a message mentioning semver. |
| `displayName` | Required non-empty string (after trimming). |
| `capabilities` | Optional; when present parses as `Capabilities` (`items`, `actions`, `refresh` booleans). Defaults to all `false` when omitted. |

Only **protocol validation failures of a received `hello`** are sticky: incompatible
`apiVersion`, wrong `id`, invalid semver `version`, empty `displayName`, malformed/unparseable
`hello` JSON, a non-`hello` first message or missing required fields. The process is killed and
the module stays `Unavailable` (its `health`, `modules.list` state and every call carry the
reason) until the daemon restarts, rather than retrying a module that speaks an incompatible
protocol on every call.

Transport failures during the handshake are **not** sticky: a missing executable, failing spawn,
EOF/exit before `hello`, timeout waiting for `hello` or an I/O error drop the connection, record
the error as `last_error` for that call and return `Unavailable`; the next call lazily starts a
fresh process and retries the handshake.

`id`, `version`, `display_name` and `capabilities` reported by the latest successful handshake are
kept in shared module state and refreshed on every respawn, so `modules.list` shows updated
metadata after a restart. Before the first success, `version` reports `0.0.0`, the display name is
the configured module id and capabilities are all `false`.

## 4. Methods

All params and results are JSON objects. Field names follow the `hive-mod-api` shapes in §6
(mostly `camelCase`, enum values `snake_case`).

| Method | Params | Result |
|---|---|---|
| `health` | `{}` | `{"status": "ready"}` or `{"status": "unavailable", "reason": "..."}` |
| `fetch` | `{"filter": {"query": null\|"text", "group": null\|"text"}}` | `FetchResult` (`items`, `truncated`) |
| `describe` | `{"itemId": "e-1"}` (item form) or `{}` (metadata form) | `ItemDetail` or module metadata, see below |
| `execute` | `{"action": "comment", "payload": {...}, "dryRun": true\|false}` | `ActionResult` |
| `configure` | `{"config": {...}}` | `{}` (any JSON value; conventionally an empty object) |
| `attachments` | reserved for v1.1 (T32) | not called yet; a module may answer error code `unsupported` |

### `health`

Params `{}`. `{"status": "ready"}` marks the module healthy; `{"status": "unavailable",
"reason": "..."}` reports a readable reason (for example a missing external CLI). Any other
status or a malformed result is reported as unavailable with an `invalid health status` reason.

### `fetch`

Params: `{"filter": {"query": ..., "group": ...}}`, where both fields are optional strings (the
daemon serializes missing filters as `null`). `query` is a case-insensitive substring of title or
id; `group` matches the item's `subtitle`. Result: a `FetchResult`:

```json
{
  "items": [
    {
      "id": "e-1",
      "title": "Echo one",
      "subtitle": "Board A",
      "state": "todo",
      "labels": ["bug"],
      "updatedAt": 1700000000,
      "url": "https://example.test/e-1",
      "truncatedGroup": false
    }
  ],
  "truncated": false
}
```

Only `id` and `title` are required on an item; the other fields default (`labels: []`,
`updatedAt: null`, `truncatedGroup: false`). Set `truncatedGroup: true` when the source cut the
item's group (for example at a 100-item limit), and `truncated: true` when the module dropped
items because of its own limits.

### `describe`

Two forms share the method name:

- **Item form** — params `{"itemId": "e-1"}`. Result is an `ItemDetail`:

  ```json
  {
    "item": {"id": "e-1", "title": "Echo one", "...": "..."},
    "description": "Echo item e-1",
    "fields": [],
    "actions": [{"id": "comment", "...": "..."}]
  }
  ```

  This is what the daemon calls for `modules.item`, for `ActionSpec` resolution and before
  actions. Unknown ids should return error code `not_found`.

- **Metadata form** — params `{}` (no `itemId`). Result is module metadata:

  ```json
  {
    "kind": "tracker",
    "labels": ["bug", "feature"],
    "fields": [],
    "actions": [],
    "rateLimits": {"execute_per_min": 60}
  }
  ```

The daemon's `Module::describe` always uses the item form; the metadata form is available for
tooling and future UI use.

### `execute`

Params:

```json
{
  "action": "comment",
  "payload": {"item_id": "e-1", "text": "hi"},
  "dryRun": true
}
```

- `action` is the `ActionSpec.id` from `describe`.
- `payload` is the action payload object. For item actions the host always inserts `item_id`
  (the item id from `modules.act`) into the payload before calling the module; user-supplied
  fields are passed through unchanged.
- `dryRun: true` means **preview only**: the module must not mutate anything and should return
  what it would send (for example in `payloadPreview`). The daemon records a dry-run as a
  `proposed` audit row and never invalidates the item cache for it.
- `dryRun: false` performs the write; a successful result is recorded as `done` and invalidates
  the module's item cache.

Result is an `ActionResult`:

```json
{
  "message": "dry-run comment",
  "dryRun": true,
  "payloadPreview": {"item_id": "e-1", "text": "hi"}
}
```

`message` is shown to the user; `payloadPreview` is optional (`null`/omitted when not a preview).

### `configure`

Params: `{"config": {...}}` — the module's own config section. Result `{}` when the config is
accepted. Return error code `invalid` or `rejected` with a readable message to refuse it; the
daemon logs a warning and records the module's last error without stopping the daemon. The
daemon calls `configure` at startup for enabled modules that have a `[modules.<id>]` section and
on the `modules.configure` IPC method. The launch table `[modules.external.<id>]` is not passed
through `configure`.

### `attachments`

Reserved for v1.1 attachments (T32). The daemon does not call it yet; modules may answer
`{"code": "unsupported", "message": "..."}` (unknown codes map to `Failed`, see §5).

## 5. Error codes

`error.code` maps to the `hive-mod-api` `ModuleError` variants and then to daemon IPC errors:

| `error.code` | `ModuleError` | Notes |
|---|---|---|
| `invalid` | `Invalid` | Invalid input/params; IPC `invalid_request` |
| `not_found` | `NotFound` | Unknown item/action; IPC `not_found` |
| `rejected` | `Rejected` | Module refused the request (e.g. configure); IPC `conflict` |
| `failed` | `Failed` | Action or operation failed; IPC `internal` |
| `unavailable` | `Unavailable` | Source/CLI unavailable; IPC `timeout` when the message contains `timed out`, otherwise `internal` |
| anything else (e.g. `unsupported`) | `Failed` | Unknown codes are treated as `Failed` |

A missing `message` defaults to `module returned an error`. Transport failures are generated by the
adapter, not by the module: a timeout becomes `Unavailable("module `<id>` timed out after ...")`,
EOF/exit becomes `Unavailable("module `<id>` exited unexpectedly ...")` and I/O or protocol
errors become `Unavailable`/`Failed`. Only a timeout, EOF/exit or I/O error drops the connection
and forces a lazy respawn on the next call; a module-level error response keeps the process
running.

## 6. Item, action and result JSON shapes

Shapes are defined by `hive-mod-api` (`item.rs`, `action.rs`, `module.rs`) and serialized as
follows:

```json
{
  "id": "e-1",
  "title": "Echo one",
  "subtitle": "Board A",
  "state": "todo",
  "labels": ["bug"],
  "updatedAt": 1700000000,
  "url": "https://example.test/e-1",
  "truncatedGroup": false
}
```

```json
{
  "id": "comment",
  "label": "Comment",
  "sideEffect": "write",
  "requiresConfirmation": true,
  "fields": [
    {"id": "text", "label": "Text", "kind": "text", "required": true}
  ],
  "idempotentPer": null,
  "rateLimitPerMin": null
}
```

- Struct fields use `camelCase` (`sideEffect`, `requiresConfirmation`, `idempotentPer`,
  `rateLimitPerMin`, `updatedAt`, `truncatedGroup`, `dryRun`, `payloadPreview`).
- Enum values use `snake_case`: `sideEffect` is `"read"` or `"write"`; `FieldKind` is `"text"`,
  `"duration"` or `{"select": {"options": ["a", "b"]}}`.
- `idempotentPer` is `null` (once), `"day"` or `"session"`.
- `required` on `FieldSpec` is mandatory in JSON (`true`/`false`).
- `ActionSpec` invariants, validated by the host on `modules.item`/`modules.act` before use:
  non-empty `id` and `label`, unique non-empty field ids, and **write actions must set
  `requiresConfirmation: true`**. A spec that violates them is rejected with an `invalid` error.

`ActionResult` for `execute` is `{"message": "...", "dryRun": true|false, "payloadPreview":
null|{...}}` (§4).

## 7. Configuration

External modules are registered from `~/.config/hive/config.toml` (`HIVE_CONFIG_DIR`
overrides the directory):

```toml
[modules]
enabled = ["demo", "echo"]

[modules.external.echo]
command = "/home/me/.local/bin/hive-mod-echo"
args = []
env = ["ECHO_CLI_HOME=/home/me/.config/echo", "FAKE_MODULE_CALL_LOG=/tmp/echo.log"]
```

- `[modules] enabled` lists active module ids. A module configured under
  `[modules.external.<id>]` but absent from `enabled` is listed with `enabled = false`, is never
  spawned (not even for the `modules.list` health probe), and direct calls to it (health probe,
  fetch, describe, actions, execute, configure) return a `module `<id>` is disabled` error.
  Previously cached items are an exception: `ModuleCache::items_or_fetch` may still serve them
  until the cache TTL expires (after expiry a stale snapshot may be returned with the disabled
  error attached).
- `[modules.external.<id>]` fields: `command` (executable path/name), `args` (list of strings),
  `env` (list of `KEY=VALUE` entries added to the child environment). Every `env` entry is
  validated when the config is parsed: it must contain `=` with a non-empty key, the key must not
  contain `=` or NUL, and neither key nor value may contain NUL; a malformed entry fails config
  parsing with an error that does not echo the entry or its value.
- The table key `<id>` is the module id: it must be a valid module id (`[a-z0-9_-]+`) and must
  match the `id` reported by `hello`. An invalid id is skipped with a warning in the daemon log
  instead of aborting startup.
- **Secrets never live in hive config** (ADR 0007). Config validation rejects secret-like TOML
  keys (`token`, `password`, `secret`, `key` as a case-insensitive non-alphanumeric-delimited key
  part) that carry a value, and extends the same rule to `env` entries: an env entry whose KEY
  matches those secret-like parts and has a non-empty value (for example `API_TOKEN=...`) is
  rejected at config parse time with the same style of error, without echoing the value. A module
  reads its own CLI config or credentials (`~/.config/nexus-cli/auth.json`, its own token files),
  not hive's `config.toml`.

## 8. Timeouts, isolation and respawn

- **Timeout:** every public call computes one deadline at the start (3 s `DEFAULT_TIMEOUT` minus
  the 200 ms adapter margin = 2.8 s effective). That single deadline bounds waiting for the
  per-module state mutex, process spawn, the `hello` handshake, writing the request to stdin and
  waiting for the response. Error messages show the effective timeout actually used (for example
  `timed out after 2.8s`), and a call never exceeds the host's 3 s watchdog.
- **Non-blocking writes and lock waits:** each connection has a dedicated stdin writer thread fed
  by a channel, so a module that stops reading stdin cannot block the caller past the deadline;
  the wait for the writer acknowledgement is bounded by the same deadline. Waiting for the
  module state mutex is also bounded by the remaining deadline (a competing call returns
  `Unavailable` timeout instead of waiting forever).
- **Isolation:** calls run off the daemon task. A hanging, crashing or protocol-breaking module
  degrades only itself: the call returns an error (`Unavailable`/`Failed`), the module's
  `last_error` and `modules.state` event are updated, cached items remain if present, and other
  modules, sessions and `sessions.list` continue immediately. Each module process has its own
  state and connection, so one hanging module does not block another.
- **Kill and lazy respawn:** each process is spawned in its own process group. On timeout,
  EOF/exit or I/O error the adapter kills the whole process group (`SIGKILL` to `-pid`) and
  `wait()`s the child so no zombies remain, then drops the connection and forces a lazy respawn
  on the next call. Dropping a connection does not join reader/writer threads forever: joins are
  bounded (remaining threads are detached), so a grandchild holding stdout open cannot hang the
  daemon or the state mutex. The next call starts a fresh process and performs a new `hello`
  handshake. A module that crashes or hangs on every call therefore fails each call cleanly
  without wedging the daemon.
- **Handshake failures** that are protocol validation errors (wrong `apiVersion`, wrong `id`,
  invalid semver, empty `displayName`, malformed `hello`) are fatal for the module until daemon
  restart (§3). Transport failures during the handshake (spawn error, exit/EOF before `hello`,
  timeout, I/O error) are not sticky and retry on the next call.
- On daemon shutdown the module processes are killed (connection drop kills and reaps the whole
  process group).

## 9. Writing a module

A module only needs to read JSON lines from stdin, answer requests and write JSON lines to
stdout. Minimal Rust sketch (no extra dependencies beyond `serde_json`):

```rust
use std::io::{self, BufRead, Write};
use serde_json::{json, Value};

fn send(message: &Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush(); // must flush: the daemon reads line by line
}

fn main() {
    // 1. Handshake first, before reading anything.
    send(&json!({
        "method": "hello",
        "params": {
            "apiVersion": 1,
            "id": "echo",
            "version": "0.1.0",
            "displayName": "Echo",
            "capabilities": {"items": true, "actions": true, "refresh": false}
        }
    }));

    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(request) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let id = request["id"].clone();
        let method = request["method"].as_str().unwrap_or_default();
        let response = match method {
            "health" => json!({"id": id, "result": {"status": "ready"}}),
            "fetch" => json!({"id": id, "result": {"items": [], "truncated": false}}),
            "describe" => match describe(&request["params"]) {
                Ok(detail) => json!({"id": id, "result": detail}),
                Err((code, message)) => json!({"id": id, "error": {"code": code, "message": message}}),
            },
            "execute" => json!({"id": id, "result": {
                "message": "dry-run preview",
                "dryRun": request["params"]["dryRun"].as_bool().unwrap_or(false),
                "payloadPreview": request["params"]["payload"]
            }}),
            "configure" => json!({"id": id, "result": {}}),
            other => json!({"id": id, "error": {
                "code": "unsupported",
                "message": format!("unsupported method `{other}`")
            }}),
        };
        send(&response);
    }
}
```

Checklist for module authors:

- Write only protocol JSON to stdout, log to stderr, flush stdout after every message.
- Send `hello` immediately and match the configured id and `apiVersion: 1`.
- Return error objects with one of the codes in §5 (`invalid`, `not_found`, `rejected`,
  `failed`, `unavailable`) instead of exiting on recoverable errors.
- Honour `dryRun: true` (no mutation, return a preview) and keep write action specs
  `requiresConfirmation: true`.
- Read secrets from your own config/CLI, never from hive's `config.toml`.
- Exit cleanly when stdin closes; the daemon kills the process on timeout or shutdown.

The test fixture in `hive-testkit` (`crates/hive-testkit/src/bin/fake-module.rs`) implements all
methods above with modes for hanging, crashing and invalid-handshake behaviour and is a compact
executable reference.
