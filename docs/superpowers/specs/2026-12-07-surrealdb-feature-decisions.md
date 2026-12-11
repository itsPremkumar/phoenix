# SurrealDB feature decision log

- Status: decided 2026-12-08
- Companion plan: `docs/superpowers/plans/2026-12-07-surrealdb-full-potential.md`
- Applies to: the external SurrealDB 4.0.1 server reached through
  `phoenix-surreal-engine`; schema in
  `crates/platform/storage/phoenix-storage-schema/migrations/`.

## Ground rules

1. **External server only.** No embedded engine, `mem://` endpoint or local-file
   datastore is ever added to the Phoenix client. The server process may use its
   own datastore argument; the client never opens one.
2. **One schema authority.** The append-only migration runner (checksums +
   `schema_version` ledger + drift verification) is the only place schema
   changes originate. SurrealKit `check` may inspect; it may not apply.
3. **Adopt only with a test.** A feature is ADOPTED only when a test pins the
   behavior it is adopted for; otherwise it is DEFERRED or REJECTED. A policy
   adoption with no current use (only `DEFINE SEQUENCE` today) must add that
   test with its first use.
4. **Revisit only on the recorded trigger.** A DEFER is not a backlog item until
   its trigger fires.

## Decisions

| Feature | Decision | One-line reason | Evidence |
|---|---|---|---|
| `DEFINE ACCESS` | **REJECT** | Authentication is owned by Phoenix (plugin host + `auth_user`/`auth_session`/PATs); database access methods would create a second identity authority, and no record-access user exists to use them. | No `DEFINE ACCESS` in the tree; root-only `db.signin(Root { .. })` at `phoenix-surreal-engine/src/connection/mod.rs:473,546`; auth storage in `phoenix-storage-governance-repos/src/repositories/identity.rs`. Revisit only with an approved record-access design. |
| `DEFINE API` | **REJECT** | Phoenix's HTTP surface is its own Rust host; SurrealDB-hosted endpoints would bypass Phoenix routing, auth and plugin boundaries. | No `DEFINE API` in the tree; `crates/hosts/phoenix-api/src/server.rs`; SurrealDB 4.x serves defined APIs under `/api/:namespace/:database/:endpoint`. |
| `DEFINE BUCKET` | **DEFER** (no new use) | File storage is Phoenix-owned; the one existing attachment bucket is the only justified use, and no new bucket is added without a product requirement. | Existing use: `phoenix-storage-attachments/src/bucket_store.rs:7,51-58` (`phoenix_local_files`), `attachment_store/surreal_store.rs:72-73`; `seed/README.md:90`. Guardrail: keep the `file:` backend allowlisted (`SURREAL_BUCKET_FOLDER_ALLOWLIST`) and set explicit bucket permissions. |
| `DEFINE CONFIG` | **REJECT** | It configures SurrealDB's HTTP/GraphQL API and middleware, which Phoenix does not expose; Phoenix runtime settings belong to its own typed configuration. | No `DEFINE CONFIG` in the tree; AGENTS.md rule 1 (typed configuration); SurrealDB 4.x defines it for API middleware/permissions, GraphQL exposure and default namespace/database. |
| `DEFINE MODULE` (4.x: `DEFINE EXTENSION`) | **REJECT** | Phoenix's plugin host is the only extension mechanism; loading WASM into the database would bypass plugin lifecycle, permissions and observability. | No `DEFINE MODULE` in the tree; `crates/kernel/phoenix-plugins/src/host.rs`; AGENTS.md rule 5; SurrealDB 4.x documents `MODULE` as the deprecated alias of `EXTENSION`. |
| `DEFINE SEQUENCE` | **ADOPT** (policy; no current use - first use requires a test) | Useful for monotonic counters, but sequences are database-global, so they may only back non-tenant-visible IDs; per-owner numbering keeps the Rust counter rows. First use is limited to an ID no tenant can observe. | No `DEFINE SEQUENCE` in the tree; per-owner counter `audit_source_cursor` in `0024_durability.surql:30-33`; `goal_assessment_iteration` sequence index in `0004_core.surql:575-583`. |
| Views (`DEFINE TABLE ... AS SELECT`) | **DEFER** | No measured query yet; a view is piloted only if a measured query is faster through it, otherwise it is rejected as a second copy of the truth. | No view in the tree (`AS SELECT` appears only in the plan, Task 19). Trigger: EXPLAIN/benchmark evidence on one read model. |
| `CHANGEFEED` | **ADOPT** | Replay, audit and backup pipelines depend on server-side change history. | 206 `CHANGEFEED` clauses in 20 migrations (e.g. `0001_base.surql:35,62,132`; `0099_server_permissions.surql:4,6`); `phoenix-storage-live/src/changefeed.rs:37,91`; `phoenix-storage-core-repos/src/repositories/core.rs:2997` (`SHOW CHANGES`). |
| `LIVE SELECT` | **ADOPT** | Realtime fan-out feeds SSE connections and agent event streams. | `phoenix-storage-live/src/live_hub.rs:242,333`; `phoenix-superagent/src/realtime.rs:176,184,237`; `surrealdb-query-patterns.md` findings 22-23. |
| Full-text `SEARCH` / `ANALYZER` (4.x spelling: `FULLTEXT ANALYZER`) | **ADOPT** | Lexical recall and hybrid ranking already depend on analyzers and BM25 indexes. | 26 `FULLTEXT` definitions; analyzers `0001_base.surql:4,10`; `0002_cognition.surql:55`; duplicate analyzer in `phoenix-memory-letta/src/letta/schema.rs:21`; `surrealdb-query-patterns.md` index inventory. |
| Vector indexes (HNSW vs DISKANN) | **ADOPT** | Semantic recall already depends on ANN indexes, and both kinds exist in the schema. | HNSW: `0001_base.surql:386`, `0002_cognition.surql:58`, `0014_graph.surql:58,116,166`. DISKANN: `0020_surrealdb4_agentic.surql:23,36,56`, `0021_unification.surql:19`. Inventory: `surrealdb-query-patterns.md` and `surrealdb-index-audit.md:102-134`. |
| Graph `RELATE` + traversal | **ADOPT** | Phoenix models relationships as relation tables and reads them with native graph operators. | `TYPE RELATION` in `0001_base.surql:347,359,390`; traversal `phoenix-storage-core-repos/src/repositories/task_dispatch.rs:451,547`; `RELATE` in `swarm_repository.rs:345,745,895` and `core.rs:800,3288,3488`. |
| `COMPUTED` fields | **ADOPT** | Derived read-time values (validity, recency, edge counts) cannot drift from their source the way denormalized writes can. | `0020_surrealdb4_agentic.surql:101,103,105` (`is_currently_valid`, `live_recency`, `evidence_count`). |
| `DEFINE EVENT` | **ADOPT** | Database-side invariants (supersede, run closure, audit rows) must hold for every writer, including migrations and seeds. | `0002_cognition.surql:467`; `0017_event.surql:4,24`; `0021_unification.surql:140,150` (5 events in 3 files). |
| `DEFINE FUNCTION` | **ADOPT** | Shared scoring, backfill and attestation logic runs server-side in one round trip. | `0002_cognition.surql:4-22`; `0020_surrealdb4_agentic.surql:83`; `0026_project_unification.surql:63`; `0027_audit_unification.surql:19`; `0028_proactive_cursor_unification.surql:17` (8 functions in 5 files). |
| SurrealKit `check` | **ADOPT** | Static analysis of the schema project without a database complements the CLI validate gate. | `.agents/skills/surrealkit/SKILL.md`; plan Task 24 gate list. No SurrealKit project exists in the repo yet; wire it as a read-only CI check. |
| SurrealKit `sync` / `rollout` (incl. `baseline`, `seed`) | **REJECT** | They would become a second migration authority beside the checksum-verified append-only runner. | AGENTS.md database policy; `.agents/skills/phoenix-surrealdb/SKILL.md:30-36`; plan global constraint. |
| `$auth.owner` permission model | **DEFER** (record access) | No record-access user exists today, so the predicates never evaluate; the current posture is explicit `PERMISSIONS NONE` plus application-level owner scoping. | Root-only signin `connection/mod.rs:473,546`; 20 predicates in `0026_project_unification.surql:29-57` and `0099_server_permissions.surql:5-11`; `owner` is bound as a query parameter throughout the storage repositories (e.g. `core.rs:759`, `memory_substrate.rs:1811`). Revisit only with an approved record-access design. |

## Guardrails for adopted features

- **CHANGEFEED**: retention is a data-loss window, not a cache. Every
  `DEFINE TABLE OVERWRITE` must restate all table options verbatim, including
  `CHANGEFEED`; never change retention while changing something else. `0099`
  silently changed `memory_item` from 7d to 30d and omitted the `project`
  changefeed - repair that in a new migration (plan Task 6a), never by editing
  `0099`. Consumers advance a persisted `changefeed_cursor`
  (`phoenix-storage-live/src/changefeed.rs:37`), so a retention shorter than the
  slowest consumer's lag loses events.
- **LIVE SELECT**: one upstream subscription per table per hub, shared by all
  subscribers (`live_hub.rs`); always issue `KILL $uuid` (or close the dedicated
  connection) on drop - today `Drop` only aborts the task (plan Task 12).
  Whole-table subscriptions are filtered client-side, so the fan-out bound must
  be documented. A live stream is not a source of truth: after a reconnect,
  replay from the changefeed or journal.
- **Full-text**: pin each analyzer with tokenizer/filter tests (English, code,
  CJK), keep one field/analyzer per recall path (`memory_item` carries two FTS
  indexes, `0001_base.surql:288,305`), and re-index in a new migration whenever
  an analyzer changes. Measure write cost before adding another BM25 index.
- **Vector indexes**: dimension and distance must match the embedder (384,
  COSINE today). HNSW vs DISKANN is chosen per table from measured recall and
  latency (plan Task 17), not by guesswork. ANN retrieval is global and the
  `owner_id` filter is applied afterwards (M12), so a small owner can receive
  fewer than `$pool` rows - over-fetch or document the bound.
- **Graph**: every traversal must constrain `owner_id` on the nodes or edges it
  returns; never traverse unbounded (`graph_repository.rs:410-421` loads the
  whole graph per search fallback). Prove one traversal returns the same rows as
  the manual join it replaces (plan Task 19).
- **COMPUTED**: deterministic and side-effect-free only (no writes, no
  `http::*`, no `sequence::nextval()`); never use a computed field for secrets or
  permissions. Because a function redefinition changes historical reads, do not
  use `COMPUTED` for values that must survive one (`fn::memory::recency`).
- **DEFINE EVENT**: the body runs in the writer's transaction - keep it short,
  idempotent and free of external calls, and avoid event chains. Events are
  hidden write cost (measure them) and are not a substitute for a Rust-level
  test of the invariant they enforce.
- **DEFINE FUNCTION**: pure and deterministic when called from `COMPUTED`,
  `VALUE`, `DEFAULT`, `ASSERT`, index or permission clauses. Version functions
  by adding a new one in a new migration; never edit an applied migration.
  Removing one needs a caller audit first.
- **DEFINE SEQUENCE**: database-global scope means one tenant can infer another
  tenant's volume from gaps; keep tenant-visible numbering in the per-owner Rust
  counters (`audit_source_cursor`) and reserve sequences for opaque IDs.

## Permissions posture

Survey facts (plan Task 6a, 278 tables): 217 have `PERMISSIONS NONE`, 3 are
`PERMISSIONS FULL` (`brain_file`, `brain_proposal`, `recipe_runs` in
`0023_facade_operations.surql:5,7,9` - SCHEMALESS, so no `DEFINE FIELD`, but
`owner_id` is written and indexed: `0023_facade_operations.surql:6,8,10`,
`run_repository.rs:756` writes it, `:850,870` filter on it), 38 have no
`PERMISSIONS` clause at all (SurrealDB's implicit default is FULL), and 20 carry
an explicit `owner_id = $auth.owner` predicate.

Ruling, recorded here for the 0109 migration:

- No record-access user exists: Rust signs in as root only, and `$auth` is
  never set, so `$auth.owner` predicates are inert. Do not invent record access
  in the permission migration.
- Every table gets an explicit posture: `PERMISSIONS NONE` unless it is
  deliberately owner-scoped. Removing the implicit FULL default is the goal.
- Keep the existing owner predicates for the future record-access design, but
  rely on application-level `$owner` scoping for isolation today.
- The three FULL tables and the 38 clause-less tables are the first review
  items; the per-table posture list is produced with `0109` in Task 6a, and
  every exception is documented there.

## Deferred items and their triggers

| Item | Trigger to revisit |
|---|---|
| Views | One measured query is faster through the view than the direct read (Task 19). |
| `DEFINE BUCKET` (new surfaces) | A product requirement for another server-side file store; the attachment bucket stays as-is. |
| `$auth.owner` / record access | An approved record-access design with a tested token setup. |

## Measured evidence

### Views (`DEFINE TABLE ... AS SELECT`)

**Rejected: no measured benefit** for the graph active-relations read model
(Task 19).

The production read is `SurrealGraphRepository::active_relations`:

```surql
SELECT ... FROM graph_rel
WHERE owner_id = $owner AND workspace = $ws AND expired_at = NONE;
```

Measured on the isolated SurrealDB 4.0.1 store with 350 owner-scoped
`graph_rel` rows (80 active), 10 samples per variant (server execution time):

| variant | median | average |
|---|---|---|
| current query | 31.86 ms | 32.20 ms |
| current query + index `(owner_id, workspace, expired_at)` | 13.12 ms | 14.38 ms |
| view `graph_rel_active` (active rows) + index `(owner_id, workspace)` | 14.42 ms | 14.44 ms |

An in-process repository measurement (2 runs, 20 samples each, 300 seeded
relations with 30 active) agreed that the view beats the unindexed query
(manual 38.96/61.41 ms vs view 30.75/38.06 ms) with no measurable write cost.
But the composite index delivers the same read reduction (31.86 ms -> 13.12 ms)
without duplicating every active relation into a second table, without view
maintenance on `graph_rel` writes, and without adding a view to every
backup/restore. The view is not faster than the simpler alternative, so it is
rejected.

Follow-up (not part of this slice): add the composite index in a migration if
the graph read path is hot enough to justify it.

Graph traversal parity (`->edge->node` vs the manual edge join) is covered by
`graph_traversal_matches_the_manual_mentions_join` in
`phoenix-storage-memory-graph`: both forms return the same chunk ids and
per-chunk mention counts, and the owner predicate is what keeps the walk
scoped.
