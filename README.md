# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and Nexus/Trello tasks with
confirmed writes.

**Status: pre-alpha.** M0 and M1 are done: the Rust workspace, the SQLite store, the pi RPC client,
the IPC protocol (`hive-ipc`), the `hived` daemon (unix socket, pi supervisor, event stream with
`seq`, graceful shutdown) and the `hive-cli` client (`up`, `down`, `status`, `projects`,
`sessions`, `send`, `focus`, `events`). The GUI (`hive-ui`) is next (M2).

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/roadmap.md](docs/roadmap.md) — beyond v1

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # foundation tests, expected green
cargo test --workspace -- --ignored # red specification skeleton, expected to fail (T12)
scripts/test-foundation.sh          # fmt + clippy + tests, as in CI
```

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths
  hive-store/     SQLite schema, migrations, repositories, busy retry
  hive-pi/        pi RPC client: spawn, JSONL transport, commands/events, state mapping
  hive-ipc/       daemon <-> client protocol (JSONL, methods, events, seq)
  hive-daemon/    hived binary: unix socket, pi supervisor, event stream
  hive-cli/       hive-cli binary: scripts, bar widget, diagnostics
  hive-testkit/   fake-pi and shared fixtures
scripts/          test and soak helpers
```

License: MIT.
