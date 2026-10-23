# Phoenix database and storage architecture plan

**Implementation status (2026-10-23):** SurrealDB is the target primary database,
but SQLite is still the only complete application runtime. The current SurrealDB
schema/importer and selected repositories do **not** constitute an end-to-end
cutover. This plan's executable migration ledger is
[`PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md`](PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md).
No data family is considered migrated merely because its row can be copied into
`legacy_row`.

**Status:** proposed target architecture, grounded in the Phoenix schema and Alpha audit as of 2026-10-18. Phoenix is a local-only application and SQLite is its only database. This plan does not claim that every listed storage capability is implemented.

> **Revised 2026-10-22.** The executive decision below has changed. **SurrealDB is now
> Phoenix's primary database**, and this plan records what that means for the storage
> inventory, the deployment profile and the rollout. See
> [`docs/adr/ADR-012-surrealdb-primary-database.md`](docs/adr/ADR-012-surrealdb-primary-database.md)
> for the decision, its evidence and its staged port.
>
> The **shape** of this plan is unchanged and is the reason the change was safe to make:
> one engine, one owner, one backup story, a local-only install with no service to run.
> Only the engine changed. The two "hand-rolled" workarounds in the executive decision
> — the vector index and the rank fusion — are now the engine's job.

## Executive decision

Use **SurrealDB as Phoenix's only database**, with SQLite retained as the migration source and as the store for the repositories that have not been ported yet. Phoenix is scoped to a local installation, so no PostgreSQL, MySQL, Redis, MongoDB, external vector database, or remote database service is part of the target. Keep durable conversations, runs, goals, tasks, events, memory metadata, usage, and audit state in one transactional SurrealDB datastore. Keep large binary artifacts in app-managed local directories and store metadata/references in the database.

SurrealDB is embedded, and its `SurrealKV` engine is pure Rust, so the install stays self-contained and needs no C compiler. It is also the only one of the three candidates that closes the gaps this plan used to accept:

| Capability | The old plan | SurrealDB |
|---|---|---|
| Keyword search | SQLite FTS5 | A `FULLTEXT` index with BM25 and a `phoenix_prose` analyzer — a superset of FTS5 for this use |
| Semantic retrieval | Store embeddings in SQLite and rank in Rust "until local measurements justify an SQLite-compatible extension" | An **HNSW** index, maintained by the engine, with **DISKANN** available for corpora too large for RAM |
| Hybrid ranking | Fuse the two rankings in Rust | `search::rrf()` inside the database, so only the fused result crosses the wire |
| The knowledge graph | A relation table and a join | Record links and `RELATE`, so a walk is a traversal |
| Referential integrity | Hand-written cascades | `DEFINE FIELD … REFERENCE … ON DELETE CASCADE`, enforced by the engine |
| Retrieval audit | A log of the query and the hits | A trace of the candidates, the per-signal contributions and the duration |
| Change replay | A hand-rolled event journal | `CHANGEFEED` and `SHOW CHANGES`, with versionstamps |

**What changes about the install.** The datastore is a **directory**, not a file, so a backup is SurrealDB's export format beside a checksummed manifest rather than a `VACUUM INTO` snapshot. And a datastore is owned by **one process**: SurrealKV locks its directory, and Phoenix's CLI commands each open the database in their own process. Phoenix therefore either owns the datastore outright, or talks to a SurrealDB server over the loopback interface. The second is the recommended shape, because it is what the CLI already assumes, and it keeps the install local and unserved.

**What does not change.** No network exposure, no external service, no second consistency story, one backup to reason about, and one place a record lives.

The original reasoning is retained below, with the SQLite-specific parts marked, so the change is legible rather than a rewrite.

## Storage systems and their purpose

| Store / format | Phoenix purpose | Recommendation | Source of truth? |
|---|---|---|---|
| SurrealDB (`SurrealKV`) | Local threads, messages, runs, events, goals, tasks, dependencies, memory metadata, usage, audits, approvals, artifact/checkpoint metadata, skills, key/value settings | The one and only database. Keep it in the application data directory, apply the schema on every open, and do not place the live datastore on a network share. **One process owns it**: either Phoenix, or a SurrealDB server on the loopback interface that Phoenix and its CLI both connect to | Yes |
| SQLite | The migration source, and the store for the repositories that have not been ported yet | Read it once, migrate, then stop writing to it. It is a fallback, not a second store | No, after the migration |
| Local filesystem | Large generated files, imported documents, local exports, database backups, checkpoints and development fixtures | Store blobs outside the database under an application-controlled data directory; use opaque IDs, atomic temp-file writes/rename, size limits, checksums, and a metadata record in the database | Blob bytes are authoritative; the database owns metadata/access policy |
| SurrealDB full-text index | Search conversation text, memories, artifact text and indexed documents | A `FULLTEXT` index with BM25 and the `phoenix_prose` analyzer. Keep the source text in normal tables and make the index rebuildable from it | No; a rebuildable index in the same database |
| SurrealDB vector index | Semantic retrieval over memory and document chunks | An **HNSW** index on a derived table, `memory_vector`, carrying the embeddings and the embedding model/version. The record itself never holds a vector, so the model can be changed without touching a record | No; regenerate from the source content and the recorded embedding model/version |
| Local logs/metrics | Operational logs, traces, latency/resource metrics and diagnostics | Bounded structured logs and metrics in local log files or the console. Keep user-visible run/task events in the database; operational telemetry is not the workflow journal | No for application business state |
| Windows secret storage | Provider API keys and other sensitive credentials | Prefer Windows Credential Manager or DPAPI-protected local secrets; environment variables are an operator-provided fallback. Store references/metadata in config, never plaintext credentials in the database, TOML, logs, or unencrypted backups | Windows OS credential facility |
| Browser IndexedDB (optional frontend cache) | Offline drafts, cached UI state or local history for the browser | Add only for explicit offline behavior. Database-backed API state remains canonical; cache must be invalidatable and scoped to the local profile | No |
| TOML / JSON / SurrealQL schema files | Operator config, API/event payloads, schema evolution | Files, not database engines. TOML config is validated into typed Rust config; JSON contracts are versioned; the SurrealQL schema is reviewed, additive where possible, and tested from older database snapshots | Config is user/operator-owned; the schema defines the data |

### Database services Phoenix will not use

- **PostgreSQL/MySQL/MariaDB/SQL Server:** out of scope for this local-only build. The app uses its SurrealDB datastore as the sole relational database.
- **MongoDB/document DB:** out of scope; SurrealDB is the one database and structured records stay relational.
- **Elasticsearch/OpenSearch:** out of scope; use the SurrealDB full-text index with BM25 for local full-text search.
- **Dedicated vector DB (Qdrant/Weaviate/etc.):** out of scope. The semantic half of the memory store lives in the same database, in an HNSW index on a derived table, and the fusion with the lexical half happens inside the database.
- **Redis/RabbitMQ/Kafka/NATS:** out of scope; SurrealDB owns durable task claims, retries, leases and events. In-process Tokio channels may carry ephemeral notifications but never canonical state.
- **Separate time-series/analytics database:** out of scope; use bounded local logs/metrics and the database's usage records.
- **A separate vector or memory service:** out of scope. SurrealDB's *Agent Memory* product is an application tier that runs as an HTTP service with no supported in-process API; Phoenix's own memory crate is a peer of it rather than a subset, and it works offline with no API key.

## Data inventory and intended placement

| Data | Current schema / planned record | Store and access pattern | Retention, indexing and security |
|---|---|---|---|
| Threads and messages | `threads`, `messages` | SQL; owner-scoped list/detail, chronological pagination | User-configurable retention and deletion; index owner + update time; redact secrets before persistence |
| Runs and lifecycle | `runs`, `run_events` | SQL; transactional state transition + ordered append-only event write; replay by run ID and sequence | Retention by policy; immutable audit sequence; owner-scoped reads; payload size cap and redaction |
| Goals, tasks and dependencies | `goals`, `tasks`, `task_deps`, `task_events` | SQL; transactional DAG validation, task leasing/claiming, retries and event history | Keep dependency and lease indexes; owner-scoped; preserve attempt history; scheduler events must be auditable |
| Model/provider usage | `usage_records` | SQL initially; append per-call/token/cost/status record and aggregate reports | Define privacy and retention; avoid storing prompts where not needed; aggregate for analytics |
| Memory and document metadata | `memory_items` plus planned `documents`, `chunks`, `embeddings` | SQL source/provenance; FTS index for lexical retrieval; vector index optional and rebuildable | Every item has owner, source, created/updated times, expiry/deletion state, model/version metadata; enforce delete through all derived indexes |
| Tool and security audit | `tool_audit`, planned auth/session/security audit tables | SQL append-only events with bounded structured details | Never store secrets; owner/actor and correlation IDs; retention and export policy; sensitive access controls |
| Approvals | `approvals` | SQL state machine tied to exact run/task/tool request | Expiring decision, actor, scope, decision time and audit event; never rely on frontend state |
| Artifacts / attachments | `artifacts` metadata + filesystem/object bytes | SQL stores ID, owner, path/key, media type, size, checksum, provenance; blob store holds bytes | Private by default, path/key isolation, MIME/size validation, malware scanning where appropriate, orphan cleanup and lifecycle policy |
| Checkpoints | `checkpoints` metadata + possibly blob bytes | SQL stores version, run/task, state, checksum and storage reference; large snapshots go to blob store | Versioned schema, encryption, atomic write, expiry and recovery verification; never treat an unvalidated checkpoint as executable authority |
| Skills and extensions | `skills` metadata + controlled filesystem/package content | SQL metadata, version/hash/permissions; files or object store hold code/docs | Trusted operator boundary; signature/hash validation, explicit capability grants, audit, rollback and removal behavior |
| Configuration and preferences | `kv` or typed config | Small non-secret settings in SQL/TOML; secrets in OS/managed secret store | Namespace and schema version; validate on load; no API key values in sample config or logs |
| Backups and exports | SQLite backup plus artifact manifest/blobs | SQLite online backup to a separate local backup directory or operator-selected removable drive | Encryption, checksum, retention, restore drills; backups are not complete until restore has been exercised |
| Search indexes | SQLite FTS5; optional local vector ranking | Rebuildable derivative keyed to source ID and content version | Apply local profile visibility rules before returning results; deletion removes source and derived rows; record embedding model/version |
| Logs/traces/metrics | Local diagnostic output | Bounded structured events and metrics in rotated local files or console; no unbounded SQL log table | Redact secrets, apply retention, correlate with run/task IDs without exposing prompts unnecessarily |

The current migrations contain operational tables for threads, messages, runs, run events, tasks, task dependencies, task-run links, goals, memory items, usage records, tool audit, approvals, artifacts, checkpoints, skills and key/value data. Migration 0004 adds task leases and task events; migration 0005 links task attempts to the Rust run that executed them. Table presence is not proof that every workflow is implemented; the parity report remains authoritative for feature status.

## Local profile — sole supported deployment target

- One SurrealDB datastore in Phoenix's application data directory, never in the source checkout by default. It is a **directory**, not a file, and **one process owns it**.
- App-managed local directories for artifacts, attachments, exports and large checkpoints, with database metadata/checksums.
- The `phoenix_prose` analyzer and a BM25 full-text index when full-text search is implemented; embeddings live in an HNSW index on a derived table.
- No database server, Redis, remote object service, or external search/vector service. A SurrealDB server on the **loopback interface** is permitted, because it is the same engine on the same machine and it is what lets Phoenix's CLI and the server share one datastore; it must never be exposed to a network.
- Loopback-only API until local operator identity and authorization controls are implemented and tested.
- A supported backup/restore command and restore drill before claiming data durability.

## Rust storage interfaces

Keep application behavior behind narrow Rust traits so the agent and API do not know which database is active:

- `WorkflowStore`: the transactional core — threads, messages, runs, goals, tasks, leases, events.
- `MemoryStore`: the memory source metadata, provenance, retention, full-text and vector indexes.
- `ArtifactStore`: local bytes, bounded read/write, checksum, atomic publication, delete and object metadata.
- `SecretProvider`: resolve a named secret from Windows OS storage; never return it in debug output.
- `TelemetrySink`: structured local logs, counters and histograms with bounded labels.

Traits should expose domain operations, not raw SQL. Use transaction methods for invariants such as run+event append, task claim+lease+event, and task completion+evidence+event. There is one adapter per engine and its contract tests prove state-transition, ownership, ordering and failure behavior.

**The seam is asynchronous.** SurrealDB's Rust API is asynchronous only, so the trait must be asynchronous too, or every one of the storage layer's public functions would have to change signature at the port. The SQLite adapter wraps `rusqlite` in `spawn_blocking`, which the code already does. Do not build database portability abstractions for unsupported server databases.

## Migration and rollout sequence

The port is staged, and the order follows the data rather than convenience. The full
decision and its evidence are in
[`docs/adr/ADR-012-surrealdb-primary-database.md`](docs/adr/ADR-012-surrealdb-primary-database.md).

1. **Build the asynchronous `Engine` seam.** The `WorkflowStore` and `MemoryStore`
   traits this plan already specifies, with a SQLite adapter that wraps `rusqlite` in
   `spawn_blocking`. This is the prerequisite for everything below, and it is worth
   having on its own: it removes the implicit dependency on a single-writer engine and
   it implements a trait the plan has claimed since 2026-10-18 and no code implements.
2. **Prove parity before moving anything.** Every existing repository test runs
   against both engines, so a divergence is found by a test rather than by a user.
3. **Move the agent memory and retrieval store.** It is the most document-shaped data
   and the largest gain: HNSW, `search::rrf()` inside the database, the knowledge graph
   as record links, and the retrieval traces.
4. **Move the task graph and the workforce.** The dependency graph and the swarm
   membership become traversals rather than joins.
5. **Move the event journal and the usage records.** They become a versionstamped
   changefeed rather than a hand-rolled one.
6. **Move the relational core last.** Threads, messages, runs, identity and approvals
   are the highest-risk, lowest-gain part, and they carry the most cross-table
   invariants.
7. **Cut over, and keep the SQLite file.** The `[database] engine` setting chooses
   between the two, so a rollback is a configuration change. SQLite is not deleted
   until the last repository has moved and a restore drill has passed on both.

### Full SQLite-to-SurrealDB completion ledger

The source schema has many more tables than the current typed migration map. Keep
three statuses distinct:

1. **Mapped:** the row is converted to a typed SurrealDB record. This is data
   preservation, not yet behavior parity.
2. **Repository complete:** all production operations for that domain use a
   SurrealDB adapter and SQLite/SurrealDB contract behavior is equivalent.
3. **Cut over:** service, CLI commands, background workers, API routes and frontend
   flows use that adapter; no SQLite connection is opened for that domain.

Current typed/mapped families (not all fully cut over):

| Family | Current SurrealDB representation | Remaining completion work |
|---|---|---|
| Conversations/context | `thread`, `message`, `context_window`, `context_window_message` | Inject one repository set into API and agent; port deletes, pagination, branching, uploads, feedback, suggestions, artifacts and complete context lifecycle |
| Runs/events/approvals | `run`, `run_event`, `approval` | Replace all agent/orchestrator lifecycle calls and task/approval transactions; preserve replay cursors, recovery, cancellation, tool ledger and idempotency |
| Task/goal/workforce graph | `task`, `goal`, `bot`, `swarm`, `task_dep`, `swarm_member` | Port claims/leases/retries/dependencies/events/comments/attachments/routes, profiles, messages, kill switches, heartbeat and cross-domain invariants |
| Agent memory | Memory tiers, vectors, relations, recall/consolidation traces, preferences, summaries, beliefs, experiences, lifecycle/conflicts/proposals | Finish advanced HTTP/frontend contract, jobs and all maintenance/review semantics; dimension/model migration and measured retrieval/index behavior |
| Identity/auth | `auth_user`, `auth_session`, `personal_access_token` | Complete password/token/session lifecycle, auth middleware, CLI auth and owner authorization in the actual server |
| Automations | `automation`, `automation_run`, `automation_receipt` | Finish API/worker/scheduler injection and transactional scheduling/receipt invariants |
| Audit and settings | `audit_event`, `kv` | Wire every caller, define retention and secret exclusion, CLI access through the owning process |

Unmapped application tables are archived by the importer as `legacy_row`; this
allows recovery but does not make them queryable through Phoenix domain APIs. Audit
the live SQLite schema and callers, then port active families with typed records and
repository methods. Retire only a compatibility table whose caller has been removed
and whose data is intentionally disposable or converted.

| Outstanding active domain family | Representative SQLite data | SurrealDB form and useful engine capability |
|---|---|---|
| Workflows and schedules | workflow plans/runs/events/triggers/quarantine/worktrees, cron jobs/runs | Typed records, linked runs, transactional claims/leases, ordered event history, changefeeds |
| Projects, groups and companies | project locks/handoffs/evidence/events/goals/crew; groups/messages/presence/rules; company/employee/figure | Records and relation tables, bounded graph traversals, unique ownership and presence indexes |
| Skills and capabilities | skills/revisions/proposals/usage/graph, capability profiles/compositions | Versioned records and graph edges, full-text search, approval state transitions |
| Tool safety and side effects | tool invocations, permissions, credentials, notifications/delivery, audit | Immutable event records, idempotency keys, indexed state/expiry, transaction-backed state machine |
| Usage and routing | model usage/session aggregates, routing decisions, benchmark results | Append-only records, time/owner indexes and database aggregation |
| Threads and session surfaces | branches/history/feedback/uploads/artifacts/scheduled tasks/agent rosters, cross-session peers/messages | Linked typed records, scoped search and lifecycle cleanup; binary content remains files |
| Evolution and evaluation | experiments/candidates/evaluations/versions/decisions/examples, harness runs/selections/lessons | Typed history and graph provenance; indexes for experiment/state and reproducible lineage |
| Memory adjacent state | affective/scenario, epistemic, brain files/proposals, cognitive tables not covered by canonical memory adapter | Typed records and relations; memory policy remains Phoenix Rust code |
| Operations and compatibility | operations, assistant compatibility, nested groups, project instructions, repair/war-room and remaining schema tables | Explicitly classify as active, deprecated, or derived; then port, retire, or rebuild with audited mapping |

#### Files that remain files

Do not put every byte in SurrealDB. These are durable stores with a different
purpose, not SQLite database gaps:

- Large generated artifacts, attachments, imported source documents and checkpoint
  payloads remain in app-managed directories. SurrealDB stores owner, opaque relative
  key, size, MIME type, checksum, provenance and lifecycle state. Use bounded, atomic
  writes and verify checksums during restore.
- Project/workspace files and source code remain in their directories or Git. The
  database stores metadata, ownership, task/run references and checksummed snapshots.
- Operator configuration remains TOML/JSON; provider secrets belong in the OS secret
  store or an explicitly configured secret provider. Never migrate plaintext secrets
  into records, logs or exports.
- Logs and metrics remain bounded local telemetry. Business events, audit records and
  workflow history belong in SurrealDB.
- SQLite remains only as the untouched migration/rollback source until the cutover
  gates pass; it is not a second runtime store after a domain is cut over.

No custom Rust database or general-purpose storage engine is planned. Use Rust for
Phoenix-specific policy, repository adapters, embedding/outbox orchestration and
filesystem blob lifecycle only when SurrealDB does not provide that capability.
Before proposing a custom persistent subsystem, record the concrete missing
capability, verify it is absent in the pinned SurrealDB version, and constrain the
implementation to that gap with checksums, recovery, migration and parity behavior.

#### Completion gates for the whole conversion

- Every table in a real migrated installation has a disposition: typed active
  mapping, explicitly derived/rebuildable, intentionally retired with evidence, or
  byte-preserving archive with an owner and recovery procedure. No unexplained rows.
- Every active repository has the same domain contract on both engines until cutover;
  fixtures cover ordering, atomicity, constraints, owner isolation, failure and restart.
- Production construction uses a shared SurrealDB engine/repository bundle. Embedded
  SurrealKV has one process owner; CLI/background operations either run in that
  process or use an authenticated loopback service rather than opening the same path.
- API, agent runner, schedulers, workers and CLI have no hidden SQLite fallback when
  `database.engine = "surreal"`; unsupported domains fail startup with a named gap.
- Migration validates source row counts, mapped field/type/null conversions, record
  links, checksums and derived-index rebuilds. It is repeatable, interruption-safe,
  and leaves the source intact for rollback.
- Only after every enabled durable path and UI flow passes these checks may the
  runtime gate be removed and the default switch to SurrealDB.

## Acceptance checklist

- [ ] The SurrealDB datastore is the zero-service local install and its upgrade, backup and restore process is reproducible.
- [x] SurrealDB is the only supported database; no server database is introduced for the local-only target.
- [ ] All user-owned rows and object references enforce owner/tenant scoping in Rust and database constraints/policies where supported.
- [ ] Every task claim, lease renewal, retry, failure, cancellation and success is transactional, fenced, bounded and event-recorded.
- [ ] Artifacts and checkpoints are streamed with limits, checksums, private access and deletion/retention behavior.
- [ ] The full-text and vector indexes are rebuildable; vector provenance includes embedding model/version, and the vector lives in a derived table, not in the record.
- [ ] Every recall leaves a trace: the query, the candidates, the per-signal contributions and the duration.
- [ ] Secret values never enter the database, logs, traces, exports or unencrypted backups.
- [ ] Backup restoration, schema upgrade from supported versions, concurrent worker behavior and dependency outages have acceptance evidence.
- [x] The local-only architecture runs one database engine: SurrealDB, embedded in `phoenix serve`.

## Research references

- [SQLite: Appropriate Uses](https://www.sqlite.org/whentouse.html) — embedded/local database fit and client/server tradeoffs.
- [SQLite FTS5](https://www.sqlite.org/fts5.html) — built-in full-text-search virtual tables.
- [SurrealDB 3.3](https://surrealdb.com/docs) — HNSW and DISKANN vector indexes, BM25 full-text search, `search::rrf()`, record links and `RELATE`, `DEFINE EVENT`, changefeeds and live queries.

The references justify one embedded engine for the local app. **SurrealDB is that engine.**
SQLite and FTS5 stay in the repository for two reasons only: SQLite is the migration
source, and FTS5 is the reference for the full-text behaviour that `memory_item_fts`
reproduces.

Adding a second database is not forbidden. It is allowed when it is justified by a job
the primary engine cannot do — an analytical warehouse, a time-series store, a cache —
and it must join through the same storage seam, so the rest of Phoenix cannot tell
which engine answered. A second datastore is allowed; a second **source of truth** is
not.

