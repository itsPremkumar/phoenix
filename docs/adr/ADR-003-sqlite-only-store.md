# ADR-003: SQLite is the only durable store; Postgres is deferred behind a trait

- Status: accepted
- Date: 2026-10-19
- Scope: `crates/phoenix-storage`

## Context

Alpha's `database.backend` selects between `memory`, `sqlite` and `postgres`. SQLite is the
default and holds the application ORM and the LangGraph checkpointer in one file. Postgres
exists for multi-node deployments and uses a separate schema, separate connection pools and
separate async and sync drivers.

Phoenix is a local-first product: a single process, a single operator (or a small team on one
host), one SQLite file. The multi-node story is speculative.

## Decision

SQLite is the only durable store Phoenix ships. `phoenix-storage` keeps its repository
boundary so a second backend can be added later, but no Postgres backend is built now.

Concretely:

- One connection pool, WAL journal, a bounded busy timeout, foreign keys on.
- Migrations are embedded SQL scripts applied in order, and their names are recorded in
  `schema_migrations`.
- Entity data lives in SQLite. Only artifacts, uploads, thread workspaces and worktrees live
  on the filesystem.

## Consequences

- One storage engine to test, one failure mode to reason about, one backup story.
- The Postgres schema divergence Alpha has to manage (separate `search_path`, separate pools,
  partial migrations) does not exist here.
- Multi-node deployment is not supported by this decision. If it is ever required, the
  repository boundary in `phoenix-storage` is where the second backend goes, and the port
  plan's production-hardening phase is where it would be scoped.
- Alpha's Postgres-specific migrations (for example `0018_oauth_identity_pg_partial.py`) are
  not ported.
