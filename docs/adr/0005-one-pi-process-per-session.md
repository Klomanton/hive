# ADR 0005: One pi process per session

- **Status:** Accepted (v1.0); spawn mode (`--mode rpc`) superseded by ADR 0014

## Context

A project can have multiple parallel agents (for example multiple coders in a pipeline), and each
needs independent state, model, thinking level and stop/abort behaviour.

## Decision

Spawn exactly one `pi --mode rpc` process per session, in its own process group/session, with
`cwd` set to the project directory. Multiple sessions per project are allowed and run
concurrently up to the configured concurrency limit (ADR 0011).

## Consequences

- Aborting or closing one session does not disturb others.
- Process count scales with active sessions, bounded by `general.max_concurrent_sessions`;
  queued sessions do not spawn a process until a slot frees.
- Each process has its own JSONL transport and state machine, simplifying supervision and
  cleanup.
