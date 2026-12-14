# hive

Personal desktop workspace for [pi](https://github.com/earendil-works/pi) agents: projects from local
directories, long-lived agent sessions, history, statuses, notifications, and Nexus/Trello tasks with
confirmed writes.

**Status: pre-alpha.** The repository currently contains the Rust workspace skeleton, the SQLite
store, the IPC wire types, and the test foundation (fake-pi + fixtures). No daemon, transport, or GUI
is implemented yet.

## Documents

- [docs/spec-v1.md](docs/spec-v1.md) — behaviour and contracts (source of truth)
- [docs/plan.md](docs/plan.md) — v1 task plan (T1–T24)
- [docs/roadmap.md](docs/roadmap.md) — beyond v1

## Build and test

Requires a stable Rust toolchain (`rust-toolchain.toml`), Linux only.

```bash
cargo build --workspace
cargo test --workspace              # foundation tests, expected green
cargo test --workspace -- --ignored # red specification skeletons, expected to fail (T3–T6)
scripts/test-foundation.sh          # fmt + clippy + tests, as in CI
```

## Layout

```
crates/
  hive-core/      domain types, config, XDG paths
  hive-store/     SQLite schema, migrations, repositories
  hive-pi/        pi RPC protocol types (transport and spawn: T3)
  hive-ipc/       daemon <-> client protocol (JSONL)
  hive-daemon/    hived binary (skeleton)
  hive-cli/       hive-cli binary (skeleton)
  hive-testkit/   fake-pi and shared fixtures
scripts/          test and soak helpers
```

License: MIT.
