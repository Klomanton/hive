# ADR 0009: No worktrees or branches in v1

- **Status:** Accepted (v1.0; revisited for v1.1)

## Context

The owner decided that v1 agents work directly in the project's current working directory. A
worktree-per-task model introduces branch management, cleanup and conflict handling that is out of
scope for the first release.

## Decision

hive v1 provides no worktree creation, branch switching or per-task checkouts. All agent sessions
and shell tabs for a project run in the project's current workspace. Worktree/branch support is
deferred to v1.1 (where the plan explicitly revisits this decision).

## Consequences

- Simpler session model and fewer git side effects; hive never changes branches implicitly.
- Users who need parallel isolated checkouts manage them outside hive in v1.
- This limitation is documented in README and revisited in v1.1.
