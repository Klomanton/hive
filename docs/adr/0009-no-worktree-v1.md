# ADR 0009: No worktrees or branches in v1

- **Status:** Accepted (v1.0; revisited for v1.1, then v1.1 worktree plan cancelled 2026-12-28 — the rule stands)

## Context

The owner decided that v1 agents work directly in the project's current working directory. A
worktree-per-task model introduces branch management, cleanup and conflict handling that is out of
scope for the first release.

## Decision

hive v1 provides no worktree creation, branch switching or per-task checkouts. All agent sessions
and shell tabs for a project run in the project's current workspace. Worktree/branch support was
deferred to v1.1, where the plan revisited this decision; on 2026-12-28 the owner cancelled the v1.1
worktree tasks (T28–T31) and the rule "no worktrees" stands.

## Consequences

- Simpler session model and fewer git side effects; hive never changes branches implicitly.
- Users who need parallel isolated checkouts manage them outside hive in v1.
- This limitation is documented in README; the v1.1 worktree plan (ADR-10/ADR-11 of 14.12.2026)
  was cancelled on 2026-12-28 and is kept only as history in `docs/plan-v1.1.md`.
