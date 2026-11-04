# ADR-004: Entity data lives in SQLite; the filesystem holds only artifacts

- Status: accepted
- Date: 2026-10-19
- Scope: `crates/phoenix-storage`, `crates/plugins/memory/phoenix-memory`

## Context

Alpha persists each entity twice: an SQL repository (`alpha/persistence/<entity>/sql.py`) and
a file-backed repository (`alpha/persistence/<entity>/file.py`), selected by
`agent_storage.backend`. On top of that, `alpha/persistence/storekit/` is a file-store
substrate with atomic writes, cross-process file locks, versioned documents, a migration
registry, retention budgets and a degradation policy.

Fourteen entities therefore have two persistence implementations, and the `.alpha/` directory
tree is a second, implicit schema with 44 subdirectories.

## Decision

Phoenix has **one** persistence implementation per entity, in SQLite.

- The filesystem holds only what is genuinely a file: run artifacts, uploads, thread
  workspaces and git worktrees.
- StoreKit's substrate is not ported. Atomicity, locking and migration are SQLite's job.
- The `.alpha/` tree is an **import source**, not a target. A one-shot migration tool
  (`phoenix migrate alpha --from <install>`) reads it and writes into Phoenix's schema.

## Consequences

- One code path per entity, one set of tests, one set of failure modes.
- Alpha's file-backed degradation behaviour (a store that heals itself instead of failing
  closed) is not reproduced: Phoenix's store fails closed and reports the error.
- The `.alpha/` directory layout, including `alpha/config/paths.py`'s 26 KB of legacy path
  fallbacks, is not reproduced. The importer reads what it needs and Phoenix uses its own
  layout.
- A Phoenix install is one SQLite file plus the workspace, which makes backup and restore a
  file copy.
