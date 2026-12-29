# ADR 0017: Tracker modules are external module processes

- **Status:** Accepted (v1.1, 2026-12-28; amends ADR 0013 loading mechanism, cancels static
  tracker crates T75–T77)

## Context

ADR 0013 kept tracker integrations out of the daemon core behind the `hive-mod-api` `Module`
contract, but loaded them as statically compiled crates inside the hive workspace (`hive-mod-nexus`,
`hive-mod-trello`). In practice a tracker module changes on its own schedule, depends on the user's
local CLI tools (`~/.local/bin/nexus`, `~/.local/bin/trello`), and the Nexus module is personal and
must stay in a private repository while hive is public (MIT). Static crates in the workspace force
every module change to rebuild hive and pull module code into hive's release cycle and visibility.

## Decision

Tracker integrations are **external module processes**: a separate executable in its own repository
that talks to `hived` over a versioned JSON-lines (JSON-RPC-like) protocol on stdin/stdout.

- **Transport:** UTF-8 JSON, one message per line, request/response with `id`, notifications
  allowed. Both directions over the child's stdin/stdout; logs go to stderr.
- **Handshake:** on start the module sends `hello` whose JSON wire field is `apiVersion`
  (camelCase; prose and error messages may still call it `api_version`). The daemon checks it and
  either completes the handshake or kills the process and reports a clear error (incompatible
  `api_version`) in the module's state. The api version and handshake rules are documented in
  `docs/module-protocol.md`.
- **Methods:** `describe` (kind, labels, fields, actions, rate limits), `health` (ok/error reason,
  e.g. missing CLI), `fetch` (groups and items), `execute` (an action, with `dry_run`), and
  `attachments` (reserved for v1.1 attachments, T32). The protocol mirrors `hive-mod-api`: `Item`,
  `ActionSpec`, `FieldSpec`, `SideEffect`, `Health`.
- **Config:** `[modules] enabled = [...]` plus per-module launch sections
  `[modules.external.<id>] command = "..."`, `args = [...]`, `env = [...]`. Secrets never live in
  hive config (ADR 0007): a module reads its own CLI config (`~/.config/nexus-cli/auth.json`,
  `~/.config/trello-sync/links.json`) or its own private config.
- **Isolation:** every call has a 3 s timeout; a crash, hang or protocol error degrades only that
  module (`modules.state` / `last_error`), never sessions or other modules. The daemon restarts a
  dead module lazily on the next call.
- **Adapter:** `ExternalModule` in `hive-daemon` implements the existing `Module` trait from
  `hive-mod-api`, so the core, item cache (`module_items`), `ActionQueue` (confirmation, rate limit,
  idempotency, `module_actions` audit) and UI stay unchanged and never branch on a concrete tracker.
- **UI:** external modules appear in the Sources menu like the demo module — health and error
  state, tabs/items, actions with confirmation and dry-run; enabling/disabling is the
  `[modules] enabled` config, plus per-module settings stored outside secrets.
- **Existing CLIs:** the Trello module (public repository `hive-mod-trello`) wraps
  `~/.local/bin/trello`; the Nexus module (private repository `hive-mod-nexus`) wraps
  `~/.local/bin/nexus`. Both degrade readably when their CLI is absent.

## Consequences

- Tracker modules ship and version independently: no hive release needed to change a tracker, and
  no tracker code in the public hive repository (Nexus stays private).
- The static v1.1 tasks T75–T77 are cancelled (2026-12-28) and replaced: T75 → T81, T76/T77 →
  T79+T80; the shared protocol and daemon loader are T78. Numbers are not reused.
- The `Module` trait and module model stay as in ADR 0013; only the loading path changes
  (`ExternalModule` adapter added next to the static registry).
- A new protocol surface must be kept compatible: an `apiVersion` (prose: `api_version`) mismatch
  produces a clear error rather than undefined behaviour, and `docs/module-protocol.md` is the
  reference for module authors.
- Test fixtures use a script module in `hive-testkit`: e2e handshake/fetch/execute, a hanging
  module that must not block the daemon, a crashing module that must not affect sessions or other
  modules, and an `api_version` mismatch.
