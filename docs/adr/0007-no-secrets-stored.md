# ADR 0007: No secrets stored by hive

- **Status:** Accepted (v1.0)

## Context

Credentials for pi providers, Nexus and Trello already live in their own tool config files and
must not leak into hive's database, config, logs or repository.

## Decision

hive stores only paths and non-secret configuration: `pi` binary and `~/.pi/agent`, Nexus CLI
config path `~/.config/nexus-cli/auth.json`, Trello config path `~/.config/trello-sync/`. Config
validation rejects secret-like keys carrying values. Logs never include extension UI payloads at
`info` or secret values.

## Consequences

- No tokens/passwords in `hive.db`, `config.toml`, logs or git.
- Rotating credentials is done in the owning tool; hive picks them up through the referenced
  files/CLIs.
- The repository can remain public (MIT) without scrubbing user secrets.
