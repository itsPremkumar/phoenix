# SurrealDB production-readiness work

Status: **in progress; not production-ready**. Source changes alone do not prove
database parity. The existing datastore and backups are not cleanup targets.

## Architecture

The approved target is one `phoenix-storage-surrealdb` crate. It owns contracts,
record types, native repositories, connection settings, SurrealQL, schema/data
migrations, and backup/restore. The former `phoenix-storage` package and directory
have been removed after caller redirection and real-engine verification. Core
remains database-independent.

The storage crate depends only on lower-level core/identity domain crates.
Configuration, memory, models, MCP, API, CLI, agents, and workers may depend on
storage; storage must not depend on those services. Proposal payloads and the
shared deterministic embedding helper have one storage-owned definition.

Source layout: `contracts/`, `records/`, `repositories/`, `connection/`, `schema/`,
`backup/`, and `support/`. `compat/` temporarily holds the forwarding facade;
its remaining callers and implementation gaps must be closed before removal.

Embedded deployment has one datastore-owning backend process. Online CLI access
must go through its authenticated API; exclusive offline maintenance cannot race
the backend. Remote deployment has a SurrealDB server owning the datastore and
authenticated Phoenix clients. In-memory SurrealDB is for isolated tests, not a
production persistence fallback.

## Reference and inventory

The deletion commit is `f44afabc62b1689d52dc373f4a92b31df0c25a2c`;
read behavior from its parent, never restore its engine implementation wholesale.

```powershell
node --test scripts/surrealdb-audit.test.mjs
node --test scripts/storage-architecture.test.mjs
node scripts/surrealdb-audit.mjs --reference
node scripts/surrealdb-audit.mjs --summary --require-complete
```

The inventory is read-only and reports candidate caller/native matches. Matching
method names, compilation, or opaque imported records do **not** establish parity.
Every required operation needs behavioral, ownership, transaction, and recovery
verification. Unsupported defaults and successful no-ops must also be audited.

## Milestones and release gates

- [ ] Complete reference/current operation matrix and behavioral test mapping.
- [x] Central storage-crate consolidation, caller redirection, and deletion of the old crate.
- [ ] Canonical SurrealDB-only configuration and safe shared connection ownership.
- [ ] Checksummed, ordered schema/data migrations; populated upgrade and interruption tests.
- [ ] Core execution, accounting, approvals, audit, dependency and budget semantics.
- [ ] Coordination, project/workforce, messaging, leases and channel parity.
- [ ] Automation/workflow/queue recovery and idempotency.
- [ ] Memory/search/graph/cognition and remaining application persistence parity.
- [ ] Least-privilege runtime access, tenant isolation, query/resource limits.
- [ ] Bounded-memory verified backup and fresh-target restore; recovery rehearsal.
- [ ] Optional isolated legacy data conversion, verified before cutover.
- [ ] Remove replaced facade paths, alternate engine code/features/dependencies and stale documentation.
- [ ] Rust/API/frontend E2E, Windows deployment and measured resource budgets.

No active operation may fail with an implementation stub, fabricate success, or
silently route to another database. No feature is retired merely to pass a gate.
Data upgrades and live cutover require a fresh verified backup and an isolated
rehearsal first. Engine downgrade compatibility is never assumed.

## Verification log

- 43 post-merge storage tests pass: 29 library tests, 7 reference-based execution parity
  tests, 4 retained MCP contract tests, and 3 facade/accounting/isolation tests.
- The parser/architecture checks pass. They establish one storage package, no
  reverse application-service dependencies, one memory-proposal payload type,
  and no alternate database driver in the storage crate.
- Native repositories for autopilot, subagent batches, side effects, jobs, and
  delivery receipts are wired to the shared engine. Repeated batch completion
  and run/kind delivery identity are covered by real-engine tests.
- Backup checksum/manifest processing has bounded memory; existing backup and
  restore destinations are refused. A complete restore rehearsal remains pending.
- Legacy conversion code is isolated in `tools/phoenix-legacy-import`, outside
  the production workspace. It has not been run against user data. The unused
  alternate-engine benchmark was removed after confirming no callers or changes.
- Current inventory: 194 explicit facade gaps, 77 candidate caller matches,
  234 schema table names, and no repeated table declarations. These counts are
  method paths/static candidates, not distinct feature counts or release proof.
- The post-merge CLI check passes. The last configuration library run passed 73
  tests; the isolated importer now compiles after redirecting its decoder to the
  canonical storage-owned namespace, and no import was run. The four new isolated
  persistent restore tests pass as part of
  [the production baseline batch](PRODUCTION_BASELINE.md), bringing the current
  storage suites to 47 tests. Existing independent
  feature stores and semantic/default/recovery gaps still need audit and migration;
  central-crate consolidation is not complete application parity.

No live datastore, retained source database, or backup was deleted or migrated
during this milestone. Runtime deployment and frontend/tray E2E remain separate
release gates; earlier successful chat/build checks are not full DB certification.
