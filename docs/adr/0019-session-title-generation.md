# ADR 0019: Session titles generated from the first user message

- **Status:** Accepted (2026-12-29, automatic session titles for sessions with an auto
  placeholder title)

## Context

Session titles in hive are stored in the `sessions` table (`sessions.title`) and shown in the
sidebar, session tabs, the session header and the History page. When the GUI or
`hive-cli`/`sessions.create` creates a session without a `name`, the title is an auto placeholder:
`Session N` / `Сессия N` (with the next free per-project number), or empty. A module item's
`Run agent` action passes the item title as the session name, but ordinary new sessions all look
alike in History (`Session 1`, `Session 2`, …), which makes the history list unreadable once a
project has more than a few sessions.

pi itself records a session name in its session JSONL file when the user runs `/name`, but that
name exists only inside pi's own file, is not written when the first prompt is sent, and is not
part of hive's DB or IPC contract. The first user message is already present in pi's session file
before pi produces any answer, and a short model summary of it is a cheap, useful title.

## Decision

**Triggers and placeholder rule.** `hive_core::is_auto_session_title` decides whether a title is an
auto placeholder: `None`/empty, or `Session N` / `Сессия N` with a space and decimal digits. When a
session with such a title starts — on `sessions.create` (not while `queued`),
`start_queued_session` when a queued session actually starts, or `sessions.resume` — the daemon
spawns a detached watcher thread (`crates/hive-daemon/src/titles.rs`, `hive-title`, holding only a
`Weak<Daemon>` while the model call runs). Sessions created with a custom title (a module item
title passed as `name`, or a title set through `sessions.rename`) spawn no watcher and make no
model request.

**Source of the first user message.** The watcher polls pi's session JSONL file
(`<pi.agent_dir expanded>/sessions/*/<timestamp>_<session-id>.jsonl`, matching `{id}.jsonl` or
`*_{id}.jsonl` and preferring the most recently modified file; for a resumed session the explicit
`pi_session_file` is used) every 350 ms until the first `message` with role `user` appears. The
resolved path is cached and only re-scanned when missing, so an idle session does no directory
scan per tick. At most the first 2 MiB of the file are read, so a long session never re-reads the
whole file, and an unchanged file is skipped without parsing. The watcher stops when the session
reaches a terminal state and no user message has appeared (or the session row is gone); releasing
the `Daemon.title_tasks` dedupe id is atomic with a store re-check under the `title_tasks` lock
(locked before `store`), so a concurrent resume either keeps the watcher watching or starts a new
one, never neither.

**One-shot model call.** With the first user message (truncated to 2000 characters) the watcher
runs

```
pi --print --no-session --no-tools --no-extensions --no-skills --no-mcp
   --no-prompt-templates --no-context-files --thinking off
   [--model <general.default_model>]
   --system-prompt <TITLE_SYSTEM_PROMPT> -- <prompt>
```

in the session's project directory in its own process group with a 30 s timeout (poll + process
group kill on timeout or daemon shutdown; stdout is drained on a separate thread capped at
64 KiB so a full pipe cannot block the wait). The system prompt asks for a single-line
title of 3–8 words in the same language as the user's message, without quotes, trailing
punctuation or explanations. When `general.default_model` is empty no `--model` flag is passed and
pi's own default is used.

**Sanitize and fallback.** The reply is sanitized: the first non-empty line, a leading
`Title:`/`Заголовок:` prefix (case-insensitive), wrapping quotes/backticks/`*` and trailing
punctuation are stripped, whitespace is collapsed and the result is capped at 64 characters plus
`…` (`sanitize_generated_title`). If the call fails for any reason (no `pi` binary, spawn error,
timeout, non-zero exit, empty output), the title falls back to a heuristic: the first non-empty
line of the first user message with leading markdown markers (`#`, `-`, `*`, `>`) stripped,
whitespace collapsed and capped at 60 characters plus `…` (`fallback_title`). A session only
fails into the fallback once; both paths store a title.

**Writing and publishing.** The generated title is written by `titles::set_generated_title`: the
store lock covers both the auto-placeholder check and the write, so a custom title that arrived
meanwhile (module title, `sessions.rename`) is never overwritten. It publishes `sessions.updated`
and sets `status_dirty`; the GUI applies it to the open tab,
the session header/pane title, `known_sessions`, and — via the new `HistoryView::upsert` — to an
already open History page (re-applying filters and search, replacing the row in place). No DB
schema, IPC method or config change is introduced; titles live in hive's `sessions.title`, not in
pi's session file.

## Consequences

- New sessions with auto titles produce one extra short model request using `general.default_model`
  (or pi's default when it is empty). Sessions created with a custom title produce none.
- The request runs in a detached thread with a 30 s timeout and a `Weak<Daemon>` reference, so it
  never blocks daemon shutdown, IPC handling, session start or the GUI.
- A generator request already in flight when the daemon process exits may finish in the background
  up to the 30 s timeout (the detached thread checks the dead daemon before writing the title).
- Generation works offline: without `pi` or on any error the first-line fallback still gives a
  readable title. Markdown-heavy first messages may yield a plain-text fallback title.
- No schema migration, no new IPC methods/events and no config keys: the feature only adds a
  daemon module, `sessions.updated` publishing, `HistoryView::upsert` and the
  `sessions.title` update; existing stores and clients are compatible.
- pi's own `/name` command in the session file is not the source of the title: hive keeps titles
  in its own DB, and a pi-side name does not change hive's History. A later rename in hive is
  preserved because generation only replaces placeholders and only once.
- Covered by `crates/hive-daemon/src/titles.rs` unit tests, daemon e2e
  `crates/hive-daemon/tests/session_titles.rs`, `hive-core` domain tests, fake-console print-mode
  tests (`hive-testkit/tests/fake_console.rs`) and the GUI test
  `generated_title_updates_open_tab_header_and_history`.

## Alternatives considered

- **Heuristic-only titles (no model call).** Truncating the first user message is free and works
  offline, but raw first messages are often instructions, stack traces or code and make a poor
  History list. The heuristic is kept as the fallback; a model call gives short readable titles.
- **Direct provider HTTP client in the daemon.** Calling the model provider directly would require
  hive to know provider endpoints, credentials and model names, duplicating pi's provider
  configuration and violating the no-secrets-in-config rule (ADR 0007). Reusing `pi --print` keeps
  model access, auth and provider routing inside pi.
- **Intercepting PTY input or parsing OSC output.** The first user prompt is already in pi's
  session JSONL file, whereas intercepting console keystrokes would mix terminal input with
  pasted text, bracketed paste and IME, and parsing the live vt100 stream to reconstruct messages
  is fragile. Watching the JSONL file is deterministic and survives resumes.
- **Generation at creation time from the initial prompt only.** Creating a session often has no
  prompt yet (the user types in the console); the watcher on the session file also covers queued
  sessions, resumed sessions and the common case of typing the first message in pi's TUI.
