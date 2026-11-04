# SurrealDB Agent Memory and Phoenix: local-first integration guide

**Research checked:** 2026-10-22 against the official SurrealDB product, pricing, and Agent Memory documentation.  
**Purpose:** decide whether the Agent Memory product itself fits Phoenix's fully local/free alpha, and record the strongest practical way to use its ideas and SurrealDB's database features.

## Direct answer: is Agent Memory itself fully free and local?

**No—not as a supported, fully local, embedded, no-cost product that Phoenix can bundle today.** There are two separate products:

1. **SurrealDB database engine:** can be embedded in Phoenix's Rust process, persists locally with SurrealKV, and can be used without a Cloud account. This is the path Phoenix's local alpha can use. Its core is under BSL 1.1 (source-available, not OSI open source today); review the Additional Use Grant for the intended distribution/use. The database can still incur local hardware, electricity, support and engineering costs.
2. **SurrealDB Agent Memory:** a separate application tier/server in front of SurrealDB. The current quickstart documents HTTP, MCP, and generated SDKs against a deployed Agent Memory instance. The docs explicitly say there is **no supported in-process API** that runs extraction and recall inside an application binary without the Agent Memory server. The product page publishes a free Sandbox allowance of **3 million tokens, one-off**, and paid monthly hosted plans. It lists self-hosted/air-gapped deployment as an Enterprise qualifying engagement. Do not treat the Sandbox as a permanent, offline, local free install.

Therefore, Phoenix should use SurrealDB's no-subscription local database and build/own its Rust memory domain layer. It can adopt Agent Memory's strongest patterns (provenance, reconciliation, temporal history, tiered retrieval, graph-aware RAG and traces) without claiming to embed or redistribute the separate Agent Memory product. Revisit the official terms before any commercial distribution or a decision to use the Agent Memory service.

## Agent Memory capabilities, and whether Phoenix can use them locally

| Agent Memory capability | Product-level behavior described in docs | Free local Phoenix path |
|---|---|---|
| Contexts and scopes | Isolated memory contexts, principals, delegated identity and grants | Model owner/workspace/project scope in Phoenix. Put owner/scope predicates in every storage query and test them. Use separate Surreal namespaces/databases only when deployment isolation actually requires it. |
| Structured entities/facts/relations | Entity extraction, identity resolution, attributes and typed graph relations | Use Rust domain types and SurrealDB record links/`RELATE`; make model extraction optional and approval-aware. |
| Source provenance and spans | Facts retain source kind/reference, session/turn, quote offsets, trust and lineage | Persist source thread/message/document IDs and byte/character spans. The Memory UI can open the exact source. |
| Reconciliation | Corrections supersede prior facts; competing provenance becomes uncertainty instead of silently overwriting | Implement deterministic policy in Phoenix memory service first; use stable subject/predicate/scope keys, source authority, confidence floor, and conflict records. Never trust an LLM to resolve conflicting facts without policy. |
| Tri-temporal facts | Distinguishes database/system history, when learned, and when true in the world | Store `observed_at`/`known_at`, `valid_from`, `valid_to`, and supersession lineage. Use append/history records rather than overwriting. Treat SurrealKV VERSION support as a separate tested feature, not a substitute for application-level temporal fields. |
| BM25 + vector + RRF | Separate lexical and vector passes are fused; graph signals can re-rank document results | Use FULLTEXT/BM25 and HNSW vector index in SurrealDB; fuse only after real query fixtures pass. Exact retrieval first for small corpora. |
| Graph-assisted recall | Entity graph, document links, keywords, one-/two-hop related evidence; document `hybrid_graph` ranking uses structural signals | Use typed edges with scope, provenance and confidence. Retrieve scoped seeds, then bounded 1–2 hop expansion, rank/filter in a single query where supported. Keep a strict hop/fan-out cap. |
| Tiered answers | Structured seed reads, cached prior response, hybrid retrieval, then explicit escalation | Phoenix-native ladder: (1) exact keyed fact / direct database lookup; (2) validated, dependency-aware response reuse if a synthesis model is enabled; (3) lexical/vector/hybrid retrieval and model synthesis only if configured; (4) wider search or full context only on uncertainty/explicit request. A no-model configuration still answers retrieval and direct lookups. |
| Retrieval/decision/response traces | Graph-resident traces record candidates/signals, reconciliation outcomes, and answer/model metadata | Store bounded, redacted `memory_recall_trace`, `memory_decision_trace` and `memory_response_trace` records. Expose candidate source and reason in the UI. Avoid raw secrets and unbounded prompt duplication. |
| Semantic cache | Similar answers may be reused while referenced facts remain current; corrections invalidate them | Optional Phoenix feature after memory IDs are tracked as dependencies and changes invalidate entries. Scope by owner/model/config. Disable reuse for transcript-dependent turns or uncertain answers. |
| Forget, decay, consolidation | Separate supersession, relevance decay, and user-requested erasure | Distinguish `superseded` (history retained), `dormant/expired` (excluded by default), and `forgotten/purged` (delete every derived vector/cache/edge and follow backup retention policy). Require approval for inferred durable memory by default. |
| Documents/multimodal | Chunk ingest and optional OCR/visual embeddings/speech; features can depend on external model providers | Start with text-only local parsing/chunking. Add local OCR/vision/audio only through explicit installed model adapters. Keep original files on local disk and index metadata/chunks in SurrealDB. Never label hosted model ingestion offline. |
| MCP, REST, SDK and integrations | A deployed Agent Memory service can expose REST/MCP and SDK/framework adapters | Phoenix's own MCP/API should call Phoenix memory service methods. Avoid an extra Agent Memory server in the local architecture. An optional external adapter can be studied later, with separate auth, cost, data transfer and vendor-failure handling. |

## Recommended Phoenix architecture

```text
Frontend (browser)
        │ Phoenix session auth + stable HTTP/SSE API
        ▼
Rust API / agent runtime
  ├── MemoryService (policy, extraction boundary, reconciliation, retention)
  ├── local embedder adapter (optional, versioned)
  ├── retrieval planner / evidence assembler
  └── domain storage traits
        │ typed repositories + SurrealQL adapter
        ▼
Embedded SurrealDB + local SurrealKV directory
  ├── memory facts + temporal/provenance fields
  ├── graph relation records
  ├── FULLTEXT/BM25 + vector indexes
  ├── retrieval/decision/response traces
  ├── transactional outbox + changefeed cursors
  └── thread/run/task/identity records as their ports complete
        │
        └── local files directory for originals/large artifacts
```

The browser must not connect directly to SurrealDB and must not hold a root/admin DB credential. The Rust API authenticates the user, applies ownership policy, binds values, bounds queries, and projects only authorized evidence. This keeps Phoenix's browser contract stable and avoids a second database security boundary.

Use a single owner process for the embedded SurrealKV directory. SurrealKV/RocksDB lock the database path; launching the server and a second CLI process against the same directory is not a supported sharing pattern. Route database-changing CLI operations through the Phoenix process/API, or explicitly select a separate loopback server deployment with dedicated auth. Bind loopback only in the local profile.

## Best end-to-end memory flow

### Write and learn

1. **Capture source first:** persist the user-visible message or document with stable IDs; record an idempotency key and owner/scope.
2. **Classify trust:** distinguish user-confirmed, tool-observed, imported-document, model-inferred, and system-derived content. Keep their authority levels separate.
3. **Redact secrets:** scrub credentials and personal data according to Phoenix policy before generating derived memory, logs or embeddings.
4. **Extract bounded facts:** deterministic exact patterns and explicit `remember` actions first; optionally ask a configured model for a strict typed JSON extraction with quotes/spans and confidence. Invalid, ungrounded or low-confidence output becomes a proposal, not a fact.
5. **Reconcile before write:** same-authority corrections close the previous fact's valid interval and create a superseding record. Different-source conflicts remain separate and create an uncertainty/conflict record. Don't use last-write-wins for beliefs.
6. **Commit atomically:** save memory + provenance + relations + an embedding/outbox request in one transaction. Do not rely on a post-commit async event as the only copy of work.
7. **Embed asynchronously and locally:** use the shipped deterministic embedder as a basic no-network baseline. Provide a separately installed local embedding model adapter for better semantic quality. Record model ID/revision/dimension/content hash; retry from an outbox; leave the fact BM25-searchable if embedding is unavailable.
8. **Retain the transcript:** memory summarizes/structures; it does not replace the original thread, context archive, or document. Keep source links and spans resolvable.

### Read, retrieve and answer

1. Authenticate caller and freeze the owner/workspace/scope/temporal filter for the whole query.
2. Try a bounded exact structured lookup for keyed facts, preferences, instructions and direct relationships. Do not call an LLM for deterministic reads.
3. If the question is document-like, run BM25; if it is paraphrased, run vector KNN; use hybrid RRF as the default for open natural-language questions. Keep `bm25` and vector-only debug modes available for troubleshooting.
4. Only turn on HNSW after confirming the declared dimension, correct `F32`/`F64` representation, vector-to-record join, owner/scope filter and `EXPLAIN FULL` plan. For small installations, benchmark exact search; it can be simpler and more accurate. Consider DISKANN only when vector corpus size/RAM tests justify it and the pinned engine/platform supports it.
5. Expand the top seeds through relevant graph edges with depth ≤2 and strict fan-out caps. Exclude expired/refuted/forgotten facts and edges outside caller scope. A graph edge should carry a relation kind, source/provenance, confidence, valid times and owner/scope.
6. Rerank candidates in a transparent score stage that can incorporate lexical rank, vector rank, graph evidence, source authority, confidence, recency, access/reinforcement and policy. Keep hard permission/validity filters separate from soft relevance scores.
7. Build a bounded evidence packet with exact excerpts and IDs. Ask a model to synthesize only when one is configured and the question needs synthesis. Require the response to cite memory/source IDs; distinguish inference from stored fact.
8. Persist a retrieval trace with mode, filters, index/model version, candidate IDs, rank/score contributions, final hits and latency. Redact query content if it can contain secrets; apply retention controls.
9. If evidence is thin or conflicts, widen candidates or ask a focused clarification. Escalate to expensive query decomposition/HyDE/reranking only if an opt-in provider exists and the user/config permits it. In local no-model mode, return evidence and say synthesis is unavailable.
10. Reinforce records only when the answer was actually used/accepted. Reused answers must depend on still-current evidence; invalidate by cited memory IDs when those facts are superseded, forgotten, expired, or change scope.

## Suggested schema shape

Start with Phoenix domain tables, not a copy of the Agent Memory product's private/internal schema:

```text
memory_item
  id, record_id, owner_id, scope, memory_type, key, content, summary
  authority, confidence, salience, state
  known_at, valid_from, valid_to, created_at, updated_at
  source_kind, source_ref, source_span, provenance[], superseded_by
  expires_at, content_hash, embedding_status

memory_rel (SurrealDB relation table)
  in, out, kind, owner_id, scope, confidence, provenance[], valid_from, valid_to

memory_vector (derived/rebuildable)
  record_id/link, owner_id, scope, embedding[], embedding_dim, model_id, model_revision
  content_hash, updated_at

memory_conflict / memory_proposal
  involved record IDs, reason/evidence, owner/scope, approval state, timestamps

memory_recall_trace / memory_decision_trace / memory_response_trace
  bounded redacted query/action metadata, candidates/signals, evidence IDs, outcome, duration

memory_outbox
  idempotent embedding/extraction/consolidation work, attempts, next_retry_at, lease
```

Use application validation even when SurrealDB enforces schema types. Define unique indexes that match Phoenix's documented idempotency/dedup rules. Treat vector rows and indexes as derived: they can be rebuilt from canonical memory records and model metadata. Do not hard-code one HNSW index for mixed dimensions.

## How this maps to Phoenix's current repository

- Existing Phoenix memory implementation: `crates/plugins/memory/phoenix-memory` has typed memory, owner/scope policy, retrieval, decay, consolidation, confidence and proposals over the SQLite `phoenix_storage::Store`.
- Existing SurrealDB work: `crates/platform/storage/phoenix-storage-surrealdb` has a pinned Rust SDK, SurrealKV config, draft schemas, a Surreal-specific memory store, graph relations, traces, and export/import helpers.
- Missing integration: `phoenix-memory` and API routes still consume SQLite `Store`; frontend calls the SQLite-backed API. The SurrealDB memory store is not the `MemoryService` backend. Port policy/domain operations via a tested repository interface instead of bypassing `MemoryService` and rewriting the UI around raw DB records.
- Current `memory_vector` schema assumes a fixed 384 dimension. This must agree with every embedder actually used; model versioning and separate indexes/tables or a controlled migration are required for a different dimension.
- Existing schema/query claims need runtime fixtures: BM25, HNSW use, graph fetch/join, RRF return shapes, record conversion, expiry counts and trace semantics. Product docs are not proof that Phoenix's SurrealQL strings currently work.
- The previously reported merge-conflict state is no longer present. Keep the current SQLite copy intact as the alpha runtime until the repository/API parity gates are met.

### Current implementation status

The repository includes a standalone `phoenix memory surreal` CLI slice for explicit writes, local deterministic embeddings, BM25/vector hybrid recall, scoped graph expansion, listing, and owner-filtered forget. The SurrealDB API/frontend adapter is still missing; the server deliberately rejects `database.engine = surreal` rather than silently sending application writes to SQLite. The complete local alpha therefore continues to default to SQLite. The CLI uses the embedded SurrealKV directory directly, so do not run it against the same path while the Phoenix service owns that datastore.

## Delivery sequence

### 1. Make the memory contract explicit

Document input/output DTOs, stable ID and owner rules, source/provenance type, memory lifecycle states, temporal semantics, deletion contract, embedding metadata, recall explanation shape and error/fallback behavior. Add async repository traits for operations, not for arbitrary SQL strings.

### 2. Make a local vertical slice

In a fresh SurrealKV directory: initialize schema, write one user-confirmed memory, write provenance and an edge, attach an embedding, read it by ID, retrieve with BM25 and vector/hybrid modes, list its trace, supersede it, expire it, delete/forget it including derived rows, restart and repeat. Keep this path behind an explicit development configuration until verified.

### 3. Port Phoenix MemoryService semantics

Implement deduplication, keyed updates, secret scrubbing, retention, owner scoping, embedding fallback, access reinforcement, decay, consolidation proposals, approval/rejection, conflict reporting, backup/restore. Compare these outputs to existing SQLite behavior on a curated fixture corpus.

### 4. Connect API and frontend through the stable contract

Use the existing memory routes and client. Add only truthful projections for engine health, vector status, explanation/trace and graph data. Show unavailable, lexical-only and model-disabled states distinctly; do not fabricate an empty result when retrieval failed. For streaming/live changes, translate SurrealDB live events into owner-checked Phoenix SSE events and retain a resync path.

### 5. Migrate existing data with verification

Quiesce writes and take a SQLite snapshot; provide dry-run row counts and field mapping; preserve IDs/times/nulls and ownership; rebuild derived vectors only when the local model exists; reconstruct relation edges only from explicit source evidence; report unsupported rows. Verify counts/checksums/sample reads and the SQLite source remains unchanged. Keep rollback snapshot through the alpha window.

### 6. Harden and decide release defaults

Test adversarial owner isolation, forget/purge, concurrent upsert/conflicts, crash recovery, export/restore, index rebuild, backup retention, query bounds, no-network mode, frontend/API end-to-end and route parity. Make SurrealDB default only after all enabled durable repositories are ported; otherwise advertise it as an opt-in memory experiment rather than a primary database migration.

## Operational and security rules

- Local durable mode must never silently fall back to in-memory storage.
- Only one process may own an embedded database path. Cleanly stop the service before any direct filesystem-level copy/restore.
- Prefer the SDK's logical export/import backup. Checksum it, restrict file permissions, keep backups outside the live DB directory, and rehearse restore into a new path. A logical export is not a history/version archive.
- Set strict query result/depth/batch limits. Bound extraction, graph fan-out, prompt context, trace retention and retries.
- All queries bind values. Never concatenate user IDs, content, search strings or paths into SurrealQL.
- Keep API owner checks even if database `PERMISSIONS` are added. Embedded backend access often uses a privileged role, so schema permissions do not automatically make Phoenix API handlers safe.
- Preserve consent/approval defaults, explicit forget behavior, export capability, and source deletion propagation across facts, vectors, graph edges, response cache and traces.
- Expose database version, schema version, embedder model/revision, vector-index status and retrieval mode in diagnostics; don't claim advanced features when disabled or unavailable.

## Go/no-go recommendation

**Go:** use the SurrealDB database engine locally for Phoenix and build the Phoenix Rust memory layer over it, drawing from Agent Memory's documented patterns. This matches the repository's existing Rust-first memory/service design and avoids a new mandatory service.

**No-go for the free fully-local alpha:** bundling SurrealDB Agent Memory product as though it were an in-process Rust library or a fully supported no-cost self-hosted binary. The current official docs state there is no supported in-process API and only describe self-hosting/air-gapped options for qualifying Enterprise engagements. The free Sandbox is a one-off hosted token allowance, not offline unlimited use.

**Optional later path:** add an adapter for an Agent Memory endpoint if the user explicitly chooses hosted/enterprise use. Make it opt-in, keep it behind Phoenix's memory interface, disclose where text/embeddings are sent, store credentials through the secret system, and handle rate/cost limits and service failures. Never couple Phoenix's core local operation to that service.

## Official sources

- [SurrealDB Agent Memory overview](https://surrealdb.com/docs/agent-memory) — product architecture and feature scope.
- [Embedded library quickstart](https://surrealdb.com/docs/agent-memory/quickstarts/embedded) — supported integration surfaces and explicit lack of an in-process library.
- [Agent Memory pricing](https://surrealdb.com/agent-memory) — Sandbox one-off 3M tokens, hosted monthly tiers, Enterprise self-hosted/air-gapped qualification.
- [Configuration](https://surrealdb.com/docs/agent-memory/reference/configuration) — provider/model requirements, fixed Gemini embedding model and token budgets; hosted/product configuration is not equivalent to offline local inference.
- [Tiered retrieval](https://surrealdb.com/docs/agent-memory/architecture/coherence-retrieval-and-tiers), [hybrid search](https://surrealdb.com/docs/agent-memory/retrieve/hybrid-search), and [graph traversal](https://surrealdb.com/docs/agent-memory/retrieve/graph-traversal).
- [Provenance](https://surrealdb.com/docs/agent-memory/mental-model/provenance-and-traceability), [tri-temporal model](https://surrealdb.com/docs/agent-memory/architecture/tri-temporal-model), and [memory lifecycle](https://surrealdb.com/docs/agent-memory/mental-model/memory-lifecycle).
- [Traces and evolution](https://surrealdb.com/docs/agent-memory/architecture/traces-and-evolution) and [response cache](https://surrealdb.com/docs/agent-memory/tuning/caching-and-invalidation).
- [SurrealDB license](https://surrealdb.com/license) and [database pricing](https://surrealdb.com/pricing) — distinguish database engine from Agent Memory product and Cloud.
- [Rust embedding](https://surrealdb.com/docs/reference/rust/embedding) and [local SurrealKV storage](https://surrealdb.com/docs/build/embedding/storage-engines).


