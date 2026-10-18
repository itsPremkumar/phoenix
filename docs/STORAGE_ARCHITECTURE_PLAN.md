# Phoenix database and storage architecture plan

**Status:** proposed target architecture, grounded in the Phoenix schema and Alpha audit as of 2026-10-18. Phoenix is a local-only application and SQLite is its only database. This plan does not claim that every listed storage capability is implemented.

## Executive decision

Use **SQLite as Phoenix's only database**. Phoenix is scoped to a local installation, so no PostgreSQL, MySQL, Redis, MongoDB, external vector database, or remote database service is part of the target. Keep durable conversations, runs, goals, tasks, events, memory metadata, usage, and audit state in one transactional SQLite database. Keep large binary artifacts in app-managed local directories and store metadata/references in SQLite. Use SQLite FTS5 for full-text search. For future semantic retrieval, store embedding values in SQLite and compute/search them in Rust until local measurements justify an SQLite-compatible extension.

SQLite is embedded and keeps the local install self-contained. Its guidance describes it as a fit for local application storage, including desktop application file formats ([SQLite appropriate uses](https://www.sqlite.org/whentouse.html)).

## Storage systems and their purpose

| Store / format | Phoenix purpose | Recommendation | Source of truth? |
|---|---|---|---|
| SQLite | Local threads, messages, runs, events, goals, tasks, dependencies, memory metadata, usage, audits, approvals, artifact/checkpoint metadata, skills, key/value settings | The one and only database. Keep it in the application data directory, configure WAL/busy timeout, and do not place the live DB on a network share. | Yes |
| Local filesystem | Large generated files, imported documents, local exports, SQLite backups, checkpoints and development fixtures | Store blobs outside SQLite under an application-controlled data directory; use opaque IDs, atomic temp-file writes/rename, size limits, checksums, and a metadata record in SQLite. | Blob bytes are authoritative; SQLite owns metadata/access policy |
| SQLite FTS5 | Search conversation text, memories, artifact text and indexed documents | Add only when search workflows are implemented. Keep source text in normal tables/blob store and make FTS rows rebuildable from it. ([SQLite FTS5](https://www.sqlite.org/fts5.html)) | No; rebuildable index in same SQLite DB |
| SQLite embedding table (future, optional) | Semantic retrieval over memory/document chunks | First measure lexical retrieval. If semantic search proves useful, persist vectors/model/version in SQLite and do bounded similarity ranking in Rust. Evaluate a vetted SQLite extension only with local build, licensing and migration evidence. | No; regenerate from source content and recorded embedding model/version |
| Local logs/metrics | Operational logs, traces, latency/resource metrics and diagnostics | Bounded structured logs and metrics in local log files or the console. Keep user-visible run/task events in SQLite; operational telemetry is not the workflow journal. | No for application business state |
| Windows secret storage | Provider API keys and other sensitive credentials | Prefer Windows Credential Manager or DPAPI-protected local secrets; environment variables are an operator-provided fallback. Store references/metadata in config, never plaintext credentials in SQLite, TOML, logs, or unencrypted backups. | Windows OS credential facility |
| Browser IndexedDB (optional frontend cache) | Offline drafts, cached UI state or local history for the browser | Add only for explicit offline behavior. SQLite-backed API state remains canonical; cache must be invalidatable and scoped to the local profile. | No |
| TOML / JSON / SQL migration files | Operator config, API/event payloads, schema evolution | Files, not database engines. TOML config is validated into typed Rust config; JSON contracts are versioned; SQL migrations are reviewed, additive where possible, and tested from older database snapshots. | Config is user/operator-owned; migrations define schema |

### Database services Phoenix will not use

- **PostgreSQL/MySQL/MariaDB/SQL Server:** out of scope for this local-only build. The app uses its SQLite file as the sole relational database.
- **MongoDB/document DB:** out of scope; SQLite is the only database and structured records stay relational.
- **Elasticsearch/OpenSearch:** out of scope; use SQLite FTS5 for local full-text search.
- **Dedicated vector DB (Qdrant/Weaviate/etc.):** out of scope; semantic vectors, if approved by retrieval evaluation, stay in SQLite.
- **Redis/RabbitMQ/Kafka/NATS:** out of scope; SQLite owns durable task claims, retries, leases and events. In-process Tokio channels may carry ephemeral notifications but never canonical state.
- **Separate time-series/analytics database:** out of scope; use bounded local logs/metrics and SQLite usage records.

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

- One SQLite database file in Phoenix's application data directory, never in the source checkout by default.
- App-managed local directories for artifacts, attachments, exports and large checkpoints, with SQLite metadata/checksums.
- SQLite FTS5 when full-text search is implemented; embeddings, if added, are stored in SQLite.
- No database server, Redis, remote object service, or external search/vector service.
- Loopback-only API until local operator identity and authorization controls are implemented and tested.
- A supported backup/restore command and restore drill before claiming data durability.

## Rust storage interfaces

Keep application behavior behind narrow Rust traits so the agent and API do not know which database or object store is active:

- `WorkflowStore`: SQLite-backed threads, messages, runs, goals, tasks, leases, events and transactional state changes.
- `MemoryStore`: SQLite-backed source metadata, provenance, retention, FTS and optional embeddings.
- `ArtifactStore`: local bytes, bounded read/write, checksum, atomic publication, delete and object metadata.
- `SecretProvider`: resolve a named secret from Windows OS storage; never return it in debug output.
- `TelemetrySink`: structured local logs, counters and histograms with bounded labels.

Traits should expose domain operations, not raw SQL. Use transaction methods for invariants such as run+event append, task claim+lease+event, and task completion+evidence+event. There is one SQLite adapter and its contract tests prove state-transition, ownership, ordering and failure behavior. Do not build database portability abstractions for unsupported server databases.

## Migration and rollout sequence

1. **Document and harden SQLite:** add owner IDs before multi-user features; add missing foreign keys and indexes; define content and event limits; implement deletion semantics; validate additive migration/rollback policy.
2. **Define storage contracts:** move run/task/goal repository operations behind traits and centralize transactions. Keep existing API DTOs independent from storage row structs.
3. **Artifacts and backups:** implement local object/file storage with checksums and atomic publication; provide export/backup and an automated restore acceptance check.
4. **Search:** add SQLite FTS5 as a derived index with rebuild, deletion, ranking and owner-isolation tests; compare retrieval against a fixed query set.
5. **Memory semantics:** implement source/provenance/expiry/forget workflows. Add embeddings to SQLite only after a quality benchmark demonstrates value over lexical retrieval.
6. **Local operations acceptance:** publish backup frequency, retention, encryption, restore drill results, supported SQLite schema upgrade range, data deletion verification, and behavior when the local database or filesystem is unavailable.

## Acceptance checklist

- [ ] SQLite remains the zero-service local install and its upgrade/backup/restore process is reproducible.
- [x] SQLite is the only supported database; no server database is introduced for the local-only target.
- [ ] All user-owned rows and object references enforce owner/tenant scoping in Rust and database constraints/policies where supported.
- [ ] Every task claim, lease renewal, retry, failure, cancellation and success is transactional, fenced, bounded and event-recorded.
- [ ] Artifacts and checkpoints are streamed with limits, checksums, private access and deletion/retention behavior.
- [ ] SQLite FTS/vector indexes are rebuildable; vector provenance includes embedding model/version.
- [ ] Secret values never enter SQL, logs, traces, exports or unencrypted backups.
- [ ] Backup restoration, schema upgrade from supported versions, concurrent worker behavior and dependency outages have acceptance evidence.
- [x] No extra database services are part of the local-only architecture.

## Research references

- [SQLite: Appropriate Uses](https://www.sqlite.org/whentouse.html) — embedded/local database fit and client/server tradeoffs.
- [SQLite FTS5](https://www.sqlite.org/fts5.html) — built-in full-text-search virtual tables.
The references justify SQLite and FTS5 for the local app. Phoenix will not add another database service.
