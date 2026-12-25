# ADR 0004: pi owns message text, hive owns metadata history

- **Status:** Accepted (v1.0)

## Context

pi already persists full session transcripts as JSONL files under `~/.pi/agent/sessions/`.
Duplicating message bodies in hive's own store would create two sources of truth and drift.

## Decision

pi's session files are the source of truth for message text, and hive's SQLite database stores
the index and metadata: project, title, model, preset, state, pi session id/file reference and
timestamps. Resume uses `pi --session <path|id>`. History search and listing read hive metadata;
opening a session loads messages from pi.

## Consequences

- No duplicated transcript storage in `hive.db`; the database stays small and fast.
- Deleting or moving a pi session file degrades visibly (history unavailable marker) while the
  chat still opens empty and a new pi file is created on the next prompt.
- History depends on the pi agent directory being readable; paths are configuration, not secrets.
