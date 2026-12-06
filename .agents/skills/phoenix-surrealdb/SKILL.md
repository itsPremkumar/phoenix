---
name: phoenix-surrealdb
description: Develop or debug Phoenix's SurrealDB storage, schema, migrations, queries, backups, or database tests while preserving its external-server-only architecture. Use for Phoenix database changes and validation.
metadata:
  author: Phoenix project
  version: "1.0.0"
---

# Phoenix SurrealDB Development

## Architecture constraints

- Phoenix uses one external SurrealDB server as its durable store. Use the
  configured WebSocket endpoint (`PHOENIX_SURREAL_ENDPOINT` or
  `[database.surreal]`), normally `ws://127.0.0.1:8000`.
- The Rust SDK is a client library. Never add or enable an embedded storage
  engine, `mem://` endpoint, local-file datastore, or embedded database for
  tests. This is also a hard requirement in root `AGENTS.md`.
- The workspace pins the Rust client to SurrealDB `4.0.1`, with default
  features disabled and `protocol-ws` plus `rustls`. Keep the server and client
  versions aligned with `config/versions.json`; verify compatibility before
  changing either pin.
- Never expose credentials in source, logs, shell history, test output, or
  committed configuration. `phoenix.toml`, `.env`, and `operator.toml` are
  read-only to tooling; propose changes rather than editing them.

## Schema and migration workflow

- Treat Phoenix's existing migration runner, applied-migration ledger, and
  checksum/drift validation as the authority for application schema changes.
  Read the runner and its tests before modifying migration behavior.
- Preserve append-only migration history. Do not edit an already-applied
  migration or rewrite the ledger to make validation pass; add a new migration
  when the schema must change.
- Do not introduce SurrealKit `sync` or rollout as a second migration authority
  without an explicitly reviewed architecture change. SurrealKit's static
  analysis may be evaluated separately, but its output does not replace
  Phoenix's runtime migration checks.
- Validate SurrealQL using the project's actual migration parsing/execution
  rules and the pinned server version. A standalone CLI parser result may not
  reproduce Phoenix-specific migration statement boundaries; investigate both
  parser and runtime results instead of assuming either one is authoritative.

## Tests and operations

- Run datastore tests only against an isolated namespace/database on a real
  SurrealDB service, using `powershell/tests/Run-IsolatedDbTests.ps1` where
  applicable. Never run tests that mutate the live store.
- Before backup or restore work, inspect the exact server version, datastore
  backend, and supported protocol. Prove the backup is readable and verify a
  restore in an isolated target before relying on it. Do not assume WebSocket
  export support or stop a live database without an approved operational plan.
- Use the installed `surreal` CLI's `--help` and pinned-version commands to
  verify available syntax. The upstream `surrealdb-cli` skill is a reference;
  it does not override Phoenix's external-only policy.
- For query or SurrealQL work, consult the installed upstream `surrealql`,
  `surrealql-functions`, `surrealql-performance`, and `surrealdb-docs` skills
  when relevant. Prefer official, version-matched documentation.

## Verification and reporting

Follow root `AGENTS.md` for required evidence. Report the exact command and
exit code, whether the check used the pinned server/client versions, whether
it touched an isolated test database, and what remains unverified. Never
report source inspection alone as a successful database validation.
