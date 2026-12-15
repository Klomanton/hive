# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and Nexus/Trello tasks with
confirmed writes.

**Status: pre-alpha.** M0 and M1 are implemented: the Rust workspace, the SQLite store, the pi RPC
client, the IPC protocol (`hive-ipc`), the `hived` daemon (unix socket, pi supervisor, event stream
with `seq`, graceful shutdown) and the `hive-cli` client (`up`, `down`, `status`, `projects`,
`sessions`, `send`, `focus`, `events`). The full v1 test suite for M2–M6 and T72–T74 already exists
as red specification skeletons (`#[ignore = "blocked by Tn"]`); next is M2 (GUI, `hive-ui`).

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/roadmap.md](docs/roadmap.md) — beyond v1

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # green foundation tests; ignored skeletons are skipped
scripts/test-foundation.sh          # fmt + clippy + green tests, as in CI
scripts/test-spec.sh                # red specification skeletons, per-task summary; always exits 0
cargo test --workspace -- --ignored # same skeletons directly (expected to fail while tasks are open)
```

Expected test counts change as tasks are implemented and skeletons are promoted to the green suite;
see [docs/testing.md](docs/testing.md) for the test layers, task → tests map and conventions.

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths
  hive-store/     SQLite schema, migrations, repositories, busy retry
  hive-pi/        pi RPC client: spawn, JSONL transport, commands/events, state mapping
  hive-ipc/       daemon <-> client protocol (JSONL, methods, events, seq)
  hive-daemon/    hived binary: unix socket, pi supervisor, event stream, modules/notify
  hive-cli/       hive-cli binary: scripts, bar widget, diagnostics
  hive-mod-api/   embeddable module contract (Module, Item, ActionSpec, registry)
  hive-mod-demo/  demo module for v1 (fixtures, dry-run, rate limit)
  hive-ui/        GUI view models (iced comes with M2)
  hive-term/      terminal wrapper (iced_term/PTY, T21)
  hive-testkit/   fake-pi and shared fixtures
scripts/          test and soak helpers
```

License: MIT.
