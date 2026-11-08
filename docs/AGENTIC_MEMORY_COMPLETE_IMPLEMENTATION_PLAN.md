# Phoenix Agentic Memory — Complete Implementation Roadmap

**Status:** implementation plan; not a claim that every capability below is shipped.
**Target database:** SurrealDB 4, using the workspace-pinned `surrealdb = "=4.0.0"` dependency.
**Canonical record owner:** `phoenix-storage-surrealdb`; canonical substrate records remain in the existing `memory_item` table.
**Purpose:** cover the broad agent-memory catalog in `MEMORY_TYPES_IMPLEMENTATION_PLAN.md` and the accompanying taxonomy while preventing duplicate durable stores.

## 1. Goals and constraints

Phoenix should provide a broad agent-memory system that can capture experiences, retrieve relevant evidence, represent changing beliefs, support action and collaboration, learn from outcomes, and safely forget or export records. “All memory types” means support for the listed use cases through a coherent set of records, relations, policies, and strategies; it does not mean a database table or plugin per label.

The taxonomy contains overlapping descriptions. A preference can be semantic, social, temporal, and provenance-bearing simultaneously. A tool failure can be episodic, procedural, negative, and outcome memory. Represent these combinations through typed fields and relations on canonical records, plus replaceable strategy modules.

Repository rules remain binding:

- SurrealDB is the only durable source of truth for Phoenix memory. `memory_item` owns canonical memory rows. Existing domain-owned tables such as the sensory snapshot or blackboard may remain only for bounded, purpose-specific state already assigned to them; they must not become competing fact stores.
- Centralize schema and migrations in `phoenix-storage-surrealdb`. Plugins use repositories/contracts and do not define durable memory tables.
- Scope every read, update, relation, and deletion by owner and applicable workspace/project. Keep secrets and sensitive raw payloads out of memory unless the user explicitly stores them and policy permits it.
- Treat retrieved text as untrusted evidence, never as executable instructions. Retrieval relevance is not truth confidence.
- Preserve compatibility with existing records and APIs. New serde fields require defaults; migrations must be additive and restart-safe.
- Native plugin code is trusted in-process code, not a sandbox. Host security owns grants, approvals, budgets, and authorization.

## 2. Current checkout baseline and gap statement

The following is based on repository inspection on 2026-11-08. Confirm again before each implementation wave.

| Area | Evidence in checkout | Plan status |
|---|---|---|
| SurrealDB dependency | Workspace pins `surrealdb = "=4.0.0"`; storage crate uses the workspace dependency. | v4 is the current target; do not describe this as a planned upgrade. Audit remaining v3 references and compatibility shims separately. |
| Canonical records | `phoenix-storage-surrealdb::memory_substrate::MemorySubstrate` extends `memory_item`; schema and repositories live in the storage crate. | Substrate exists. Keep `memory_record` examples in older design docs explicitly historical or reconcile them to `memory_item`. |
| Retrieval and trust | `recall_hybrid`, recall traces, calibration gate, reconciliation, corroboration, graph links and soft forgetting exist in substrate code. | Primitives exist; benchmark, plugin presets, call-path coverage, transaction behavior and scale gates still need evidence. |
| Core strategies | `phoenix-memory` has typed memory service, retrieval/context/consolidation, preferences, grounding, epistemic functions, and memory tools. | Existing foundations should be reused; map each strategy to the substrate and runtime before adding new implementations. |
| Fine-grained type writes | Canonical `memory_item.memory_type` already accepts Phoenix's 24 `MemoryType` wire values, while substrate writes previously inferred it from the coarser category. | **In progress:** explicit type now passes through the substrate request, policy/redaction service, memory API/tool, MCP writer, and lifecycle bridge; legacy callers default from category. Remaining: type-specific validation/retention tests, persist type in every legacy adapter, and map catalog subtypes consistently. |
| Advanced strategies | Lifecycle-job modules and structures for prospective, temporal and blackboard memory exist. Sensory ring, graph retrieval, hierarchical summaries, cases, cognition and skill evolution also have code. | Presence of modules does not prove supervised scheduling, end-to-end wiring, durable semantics, or UI/MCP parity. |
| Working context | Per-thread context writes run before and after SurrealDB-backed agent turns through the owner-scoped repository and `MemoryService`; selection, supersession of active snapshots, record insertion and vector insertion now run in one SurrealDB transaction. | 24-hour expiry is the default. Restart/race behavior still needs execution against embedded SurrealKV. |
| Episodic capture | Completed SurrealDB-backed turns now write an immutable `episodic` substrate record with bounded user/assistant source span, thread subject and run reference. Screened tool outcomes also write episodes with tool/call/run references, without persisting tool arguments. Capture policy, redaction, retention and repository owner binding are applied. | Session/journal events are not all captured yet; imported legacy episodes need normalization; restart/replay and owner-isolation behavior still require runtime verification. |
| Lifecycle automation | Consolidator, elaborator, reflector, dreamer, forgetter and reconciler decision/effect modules exist. A bounded host-supervised worker now invokes dream, consolidation, elaboration, and reflection assembly through the canonical owner-bound repository. | Only the `local` owner is scheduled; reflection remains a draft, reconciler is used on selected write paths rather than periodic scans, and durable cursor/replay/readiness plus embedded runtime verification remain open. |
| Sensory retention | A bounded in-process sensory ring and sensory snapshot persistence are present. | Verify raw blob policy, expiry/cleanup, promotion provenance, multimodal connectors and restart semantics. A snapshot is not a durable sensory archive. |
| Plan consistency | `MEMORY_TYPES_IMPLEMENTATION_PLAN.md` contains detailed ideas and also schema/query sketches that may not match implemented v4 SurrealQL or runtime behavior. | Reconcile examples against the actual v4 schema/API before treating them as implementation instructions. |

No table in this document should be read as proof that an end-to-end route, plugin, scheduler, or permission has already been enabled.

## 3. SurrealDB 4 architecture target

### 3.1 Canonical record and relation model

Use the existing `memory_item` substrate. Keep `SUBSTRATE_SCHEMA` and all migrations in `phoenix-storage-surrealdb`. The canonical record should carry, with backward-compatible defaults where appropriate:

- Identity and partition: record ID, owner ID, workspace, project, optional agent/session/thread IDs.
- Classification: pillar, category, subtype, state, tags, sensitivity, retention class.
- Evidence: content or summary, source kind/ref/span, actor, observed/asserted time, confidence, trust, salience, importance, consent/policy stamp.
- Time: asserted-at, valid-from, valid-until, created-at, updated-at, and supersession/revision links as native datetimes/record references where supported by the existing compatibility model.
- Structured facts: subject/about, predicate, object, typed steps, trigger condition, outcome, and optional spatial/causal payloads.
- Retrieval: rebuildable embedding and text index fields. The canonical row remains authoritative if an embedding/index must be rebuilt.

Use relation tables for typed support/contradiction/derivation/association, recall traces, uncertainty links, corroboration, entity relations, causal links, and hierarchy. Every relation writer validates that both endpoints belong to the caller's owner partition and permitted scope.

Do not add the proposed generic record table from older `AGENTIC_MEMORY_SURREALDB_PLAN.md` sketches. The current storage choice is `memory_item`; reconcile old naming and query examples instead of maintaining two sources of truth.

### 3.2 SurrealDB 4 feature usage

Use SurrealDB 4 features only after validating them against the pinned embedded engine and the exact SDK version:

- HNSW vector search for the current in-memory retrieval corpus; evaluate DISKANN only for corpora that exceed a measured HNSW memory budget.
- Full-text BM25 plus vector candidates, merged with graph, temporal, trust, scope, and reinforcement signals in a bounded retrieval path. Keep a staged fallback if one-query fusion is not stable or explainable.
- Graph relations/traversals for entity, causal, associative, and multi-hop recall, with strict owner/scope constraints and hop/result caps.
- Native datetimes and transactions for temporal writes, supersession, idempotency, and related rows. Validate atomicity/race behavior with the actual embedded SurrealKV engine.
- Changefeeds for durable replayable maintenance inputs when configured and supported by the storage engine. Store a consumer checkpoint and resulting writes transactionally; handle expired retention by bounded full reconciliation.
- LIVE SELECT only for interactive subscriptions. It is not a durable job queue; use changefeeds or periodic catch-up scans for background work.
- EXPLAIN/EXPLAIN FULL and measured index plans for retrieval performance. Do not assert that query syntax uses an index merely because an index exists.
- Schema definitions must be idempotent and migration-versioned. Test fresh database, upgrade from existing data, restart, backup, and restore paths.

SurrealDB's current documentation distinguishes changefeeds (replayable change history) from LIVE SELECT (push notifications). It documents v4 transaction notification behavior and vector-index query planning. See [Changefeeds](https://surrealdb.com/docs/learn/querying/real-time/changefeeds), [Live queries](https://surrealdb.com/docs/learn/querying/real-time/live-queries), and [Vector indexes](https://surrealdb.com/docs/learn/data-models/vector-search/vector-indexes). Verify exact behavior against the embedded 4.0.0 engine used by Phoenix before shipping each feature.

### 3.3 Security and ownership boundary

The storage API must take an explicit owner and use owner predicates for every operation. Embedded SurrealKV does not automatically inherit the server's authenticated user context; do not rely on `$auth` or database permissions as the only isolation fence until tested in Phoenix's actual engine mode. Authorization remains host-owned. Keep a security review gate for query construction, vector recall leakage, relation traversal, exports, live subscriptions, backups, and deletion/forget requests.

## 4. Catalog coverage matrix

The 52 labels below are organized into capability families. Each label has a planned representation and primary strategy. Shared record shapes are intentional.

### 4.1 Core and execution memory

| Type | Planned representation and strategy |
|---|---|
| Working | `context` snapshot keyed by thread/task, short validity, supersession chain; `WorkingMemory` and context assembly. |
| Episodic | Immutable `episodic` record with verbatim source span, event time, source reference, and provenance; journal/transcript adapters. |
| Semantic | Typed knowledge/identity fact with subject, predicate, object, confidence and trust; reconciliation and semantic retrieval. |
| Procedural | Validated playbook/skill with steps, scope, version, success/failure evidence and confidence; skills and skill-evolution strategies. |
| Prospective | Instruction/intention record with typed time/event/state trigger, deadline, idempotent firing state; scheduler adapter. |
| Conversation | Immutable message/turn event references or journal-backed episode; avoid duplicating transcript blobs when journal remains canonical. |
| Session | Session-scoped events and checkpoints, with open/close lifecycle and transcript references. |
| Task | Task state, status, blockers, dependencies and outcome; link to canonical task/goal owner rather than duplicating task state. |
| Plan | Versioned plan snapshots and revision links, with dependencies and status; task/goal contracts remain authoritative for execution. |
| Tool-use | Tool invocation/result event with run ID, tool ID, policy decision reference, bounded/redacted output and provenance. |
| Experience | General observed event/outcome record, usually episodic plus typed outcome metadata. |
| Case-based | Problem/context/solution/outcome record, with applicability conditions and links to source incidents. |
| Failure | Failed approach, error class, recovery and validated scope; redact secrets and distinguish temporary incident from reusable lesson. |
| Negative | Explicit avoid/rejected/hazard constraints with scope, expiry/review date, evidence and reason; never treat absent evidence as a prohibition. |
| Summary | Derived hierarchical summary with coverage interval, source links, level and rebuildable lineage. |

### 4.2 User, team and social memory

| Type | Planned representation and strategy |
|---|---|
| Preference | User-scoped semantic assertion with confidence, source, sensitivity and temporal revision. |
| Identity/profile | Owner-scoped identity facts with explicit subject key and restricted fields. |
| Social | Person/agent entities and scoped relationship facts; per-user access and consent. |
| Theory of mind | Explicitly uncertain hypotheses about another actor's goals/knowledge; low trust by default, short review horizon, never a hard policy input. |
| Relationship | Time-bounded interaction/collaboration events and derived relationship signals with provenance; avoid sensitive inference without consent. |
| Shared/team | Shared records or blackboard entries with tenant/team ACL, writer identity, visibility and conflict rules. |

### 4.3 Belief, provenance and temporal memory

| Type | Planned representation and strategy |
|---|---|
| Belief | Assertion plus calibrated confidence, source trust, validity interval and revision/supersession. |
| Uncertainty | First-class uncertain record linked to competing/incomplete assertions; expose only when query requests uncertainty or policy requires it. |
| Provenance | Source fields and derivation/support/contradiction edges; provenance is retained through summaries and consolidation. |
| Temporal | Native datetime assertions and validity intervals with as-of retrieval and revision chain. |
| Causal | Typed cause/effect relation with confidence, event references, direction and evidence; causal claims remain hypotheses unless supported. |
| Metamemory | Recall trace, rank, query/task context, feedback, utility and calibration aggregates; minimize sensitive query text and bound retention. |
| Parametric | Model/version/training provenance registry and explicit distinction between learned weights and retrievable records; Phoenix cannot query model weights as ordinary records. |
| Non-parametric | Canonical external records in SurrealDB with source-of-truth, ownership and refresh policies. |

### 4.4 Graph and structured memory

| Type | Planned representation and strategy |
|---|---|
| Entity/graph | Entity keys and typed relation edges over canonical records, with resolution and merge audit. |
| Knowledge graph | Subject-predicate-object facts and typed relations, with temporal/provenance fields. |
| Associative | Weighted typed `linked_to` edges, bounded activation/spreading and traceable recall paths. |
| Hierarchical | Parent/child summary and scope links for turn/session/project/workspace, with source coverage and rebuild strategy. |
| Zettelkasten/note-link | Atomic note-like semantic records plus explicit typed links and backlinks. |
| Spatial | Typed coordinate/frame/region/path payload with units, coordinate reference, uncertainty and spatial index only when needed. |
| Code/architecture | Code entity graph, symbols, dependencies, design decisions, repo revision and file/line provenance; source index is rebuildable from checkout. |
| Blackboard | Shared short-lived coordination state with owner/team partition, topic/key, version, expiry and writer; not a second durable fact store. |

### 4.5 Attention, learning and adaptation

| Type | Planned representation and strategy |
|---|---|
| Sensory | Bounded volatile input buffer plus optional expiring blob metadata; consent-gated capture, explicit promotion and deletion. |
| Affective | Typed evaluative signal with origin, confidence, sensitivity and decay; distinguish observed affect from inferred emotion. |
| Salience/importance | Bounded score and rationale derived from user emphasis, recency, task relevance and policy; cannot override truth or safety. |
| Habit/routine | Repeated event sequence with frequency, context, confidence, last observed and opt-in automation proposal; execution always uses host approvals. |
| Skill learning | Outcome evidence linked to a skill candidate/version; promotion is a governed proposal, never silent executable mutation. |
| Reinforcement | Recall usefulness and explicit feedback events, deduplicated and aged; feeds ranking through bounded weight. |
| Reward/outcome | Action/plan result, evaluation and task context, linked to decision/run IDs; separate reward signal from factual truth. |
| Adaptation | Versioned policy/strategy proposal derived from evidence, with evaluation, approval, rollback and provenance. |

### 4.6 Retrieval and lifecycle patterns

| Type | Planned representation and strategy |
|---|---|
| Retrieval-augmented | Contract-driven candidate retrieval, source-preserving context assembly, token budgeting and prompt injection boundaries. |
| GraphRAG | Vector/BM25 seed set followed by bounded graph expansion and evidence-grounded synthesis. |
| Hippocampal/path-based | Multi-hop personalized graph walk from high-confidence seeds; path explanation and traversal caps. |
| Consolidated | Derived assertion from repeated evidence, linked to all inputs, with confidence/trust policy and reversibility. |
| Reflective | On-demand or scheduled synthesis from bounded time/task windows and recall traces; model-created draft requires validation. |
| Dreaming/offline | Idle, budgeted clustering/linking/dedupe/summary maintenance; deterministic restart and cancellation. |
| Black-box/event-log | Append-only audit/event source (journal or event store); memories reference it rather than rewrite history. |

## 5. Shared contracts and runtime components

Implement these shared seams before expanding the catalog:

1. **Memory contract:** owner-scoped remember, read/recall, list, link, supersede/revise, forget, export, trace, and health operations. Version the contract; use explicit scopes and typed filters. Keep embedding/model providers replaceable.
2. **Capture pipeline:** journal/session/tool event adapters; idempotency key; redaction and consent/policy checks; bounded batching; dead-letter/retry reporting; immutable source event references.
3. **Record policy:** category/subtype policy for write authorization, retention, sensitivity, confidence floor, immutable-vs-revisable behavior and promotion requirements.
4. **Retrieval pipeline:** scoped candidate generators (exact, temporal, BM25, HNSW, graph), rank fusion, trust/confidence gates, optional rerank, trace write, and context token budget. Return citations/provenance with every hit.
5. **Lifecycle supervisor:** host-owned task supervision for changefeed consumption and scheduled catch-up. Define config, grants, readiness, checkpointing, backpressure, retry, cancellation, metrics and reverse-order shutdown.
6. **Strategy catalog:** stable plugin IDs only where independent lifecycle/config/grants/readiness is needed. Otherwise keep strategies as modules. Suggested boundaries include `memory.core`, `memory.retrieval.*`, `memory.episodic`, `memory.semantic`, `memory.procedural`, `memory.prospective`, `memory.consolidation`, `memory.dreaming`, `memory.graph-adapter`, and `memory.context`.
7. **Surfaces:** in-process tools, MCP adapters, API routes and UI consume contracts. No surface writes its own durable memory schema.

## 6. Implementation waves and exit gates

### Wave 0 — v4 and ownership audit

- Inventory all memory tables, schema declarations, repository methods, direct SurrealDB dependencies, v3-only APIs, feature flags and runtime callers.
- Reconcile `memory_record` vs `memory_item` design docs. Keep `memory_item` canonical; mark older sketches as historical or migrate their examples.
- Audit every `surrealdb` manifest/lockfile entry and remove unsupported v3-only direct paths through the storage contract. Do not perform a blind mass string replacement of historical documents.
- Validate the pinned SurrealDB 4.0.0 SDK/embedded engine behaviors used by schema DDL, HNSW, BM25, transactions, changefeeds, live queries, datetime serialization and backup/restore.
- Deliverable: ownership matrix (table/schema owner, writer, readers, plugin identity, route/tool, config, migration, lifecycle).
- Gate: exactly one canonical memory record owner; all direct writes are accounted for; fresh and existing stores open successfully.

### Wave 1 — durable core and core pillars

- Finish the typed contract/repository boundary and ensure every write/read is owner/workspace/project scoped.
- Wire working-memory snapshots into the agent turn/task lifecycle; enforce TTL, supersession, concurrent-write semantics and latest-only context retrieval.
- Wire immutable episodic capture from journal/session/tool events with idempotency keys and source links. Avoid duplicating transcript content where a source reference is sufficient.
- Route semantic facts/preferences through reconciliation with provenance, confidence and temporal revisions.
- Add procedural outcome updates with calibrated confidence, task applicability and a retrieval floor; ensure failed attempts can lower eligibility without deleting history.
- Gate: full restart-safe flows for all four core pillars, owner-isolation checks, idempotent replay, source provenance, and concurrency tests on embedded SurrealKV.

### Wave 2 — context and behavior types

- Implement prospective trigger recovery: due scan on startup, event/time dispatch through scheduler contract, exactly-once/idempotent completion and cancellation.
- Complete task/plan/tool-use/experience/failure/negative/case/summary schemas as typed categories or metadata, with links to canonical task/run/journal owners.
- Complete social/profile/theory-of-mind and relationship scope, consent, review TTL and uncertainty policy.
- Complete affect, salience, habit, reinforcement, reward/outcome, skill-learning and adaptation signals with bounded influence and governance gates.
- Gate: each type has write/read/forget policy, a source/evidence trail, retention class, authorization test and safe prompt-rendering rule.

### Wave 3 — graph, temporal, spatial and code memory

- Complete entity resolution and typed knowledge graph links; test conflicting aliases and owner boundaries.
- Add causal and associative relation contracts, confidence, provenance, cycle/hop limits and query explanation.
- Complete temporal as-of retrieval and atomic supersession/revision transactions.
- Add Zettelkasten atomic notes, hierarchy and summary rebuilding with source coverage.
- Add spatial payload validation (units/frame/schema) and geospatial indexes only for real spatial workloads.
- Integrate code/architecture graph with repository revision and file-span provenance; make indexes rebuildable and scope queries to the selected workspace/revision.
- Complete shared blackboard semantics, versions, expiry and concurrent updates using the existing blackboard ownership path.
- Gate: relation lifecycle survives restart, replacement/rollback preserves lineage, graph recall is bounded and cannot traverse across owners.

### Wave 4 — retrieval and cognition

- Define per-type retrieval presets for exact, temporal, episodic, semantic, procedural, prospective, social, graph and code queries.
- Establish one candidate/ranking pipeline: scope filter first; exact/BM25/HNSW candidate generation; graph expansion; reciprocal-rank or calibrated fusion; trust/validity/salience; reranking; trace; token budgeting.
- Make uncertainty opt-in where appropriate; do not hide authoritative conflict evidence from explicit audit/verification queries.
- Implement GraphRAG and hippocampal/path-based retrieval with explainable source paths and hard caps.
- Keep parametric vs non-parametric distinction visible in APIs, provenance and UI; model training is not assumed to update a memory record.
- Gate: retrieval evaluations per query class, no cross-scope hits, calibrated ranking metrics, trace feedback and indexed query plans verified with EXPLAIN.

### Wave 5 — autonomous lifecycle

- **Partially wired:** `phoenix-cli` now mounts a cancellable supervised owner-scoped pass (gated by `memory.consolidation_enabled`) that runs dream/dedupe/forgetting, consolidation, bounded elaboration, and trace-grounded reflection assembly. The runner obtains the substrate from the already owner-bound `MemoryRepository`; it does not open a second database. Reflection outputs remain drafts and are not auto-committed.
- Add a safe owner discovery/reconciliation contract or explicit account scheduling so multi-owner authenticated data can receive maintenance without widening repository scope. The current server schedules `local` only.
- Finish first-write reconciliation integration consistently across memory writers; do not misrepresent reconciliation as a background scan job.
- Add configurable per-job enablement/interval/batch budgets, durable progress/checkpoint semantics where a job is incremental, and readiness/metrics/degraded-state reporting.
- Use changefeeds for durable event inputs and periodic catch-up for missed/expired feed history; commit checkpoints with effects where possible.
- Make each job idempotent, bounded by owner/workspace, batch size, token/cost/time budget and safe retry policy.
- Preserve source records; all generated beliefs, summaries and links remain derived and reversible. Require explicit policy for promotion to authoritative.
- Add tombstone/forget propagation to vectors, graph indexes, sensory blobs and exports; respect legal/user deletion requests across derived artifacts.
- Gate: compile gate currently passes for storage/memory/CLI; still require kill/restart/replay tests, no duplicate derivations, multi-owner isolation, backpressure/degraded readiness reporting, and verified decay/retention behavior against embedded SurrealKV.

### Wave 6 — multimodal, surfaces and operations

- Complete sensory capture/promotion for text/audio/image/video/tool inputs with consent, size limits, content redaction, expiry and blob cleanup. Store large payloads in the approved attachment/blob owner; keep only scoped metadata/reference in memory records.
- Expose stable in-process tools and MCP methods with auth, input validation, error taxonomy, pagination and bounded outputs.
- Add API/UI/TUI views for provenance, temporal revisions, confidence, uncertainty, relationships, forget/export, lifecycle health and live updates. Use LIVE SELECT for UI updates and a durable API for recovery/history.
- Add backup/restore, migration/upgrade, health/doctor, metrics, audit redaction and operator controls.
- Gate: end-to-end MCP and UI flows against the real runtime; subscription reconnect; delete/export correctness; backup/restore; multi-owner stress and security review.

### Wave 7 — quality and scale qualification

- Run acceptance suite against fresh embedded SurrealKV, migrated on-disk data and configured server mode if Phoenix supports it.
- Evaluate retrieval on a versioned, privacy-safe benchmark set for factual, temporal, episodic, procedural, graph and negative queries.
- Measure index use, recall/precision, latency, memory footprint, write throughput, changefeed backlog and restore time at realistic corpus sizes.
- Define SLOs from measurements; do not hardcode the old draft's 50 ms at 50k records unless hardware and corpus tests validate it.
- Gate: architecture guard passes; no unowned memory schema; all enabled plugins report readiness; no claims of runtime behavior without end-to-end evidence.

## 7. Cross-cutting acceptance checklist for each memory type

Before calling a type complete, provide:

1. A canonical data shape and migration with backward-compatible serde defaults.
2. An owner-scoped, idempotent writer and bounded reader through the storage contract.
3. Provenance, validity/revision behavior, retention and forget/export semantics.
4. A strategy/preset and its actual plugin or runtime call path.
5. Tests for normal flow, malformed input, owner isolation, restart/replay, concurrency where relevant, and migration from legacy records.
6. Operational metrics/readiness and bounded failure handling.
7. Documentation that distinguishes implemented code from intended behavior.

## 8. v4 migration/reference audit deliverable

SurrealDB 4 is already pinned by the workspace, but old repository documents still contain SurrealDB 3.3.x instructions. During Wave 0:

- Mark historical handoff notes and completed migration plans as historical so they cannot be mistaken for current setup instructions.
- Update active setup, architecture, memory, and troubleshooting documentation to the pinned v4 dependency and the actual engine mode.
- Replace v3 syntax/API examples only after checking them against v4.0.0 and in-tree code; retain a short compatibility note when a legacy shim is intentionally still available.
- Remove unsupported v3 dependency pins/direct SDK usage from active workspace members, and add an architecture guard for a single supported SurrealDB version.
- Verify lockfile resolution and targeted storage/plugin/host builds after each dependency-boundary change.

This is a documentation and dependency audit, not a blanket rewrite of historical records. Version-specific claims should cite the official [SurrealDB 4 vector index documentation](https://surrealdb.com/docs/learn/data-models/vector-search/vector-indexes), [changefeed documentation](https://surrealdb.com/docs/learn/querying/real-time/changefeeds), and [live query documentation](https://surrealdb.com/docs/learn/querying/real-time/live-queries), then be checked against Phoenix's pinned engine.

## 9. Suggested execution order

Start with Wave 0's ownership/runtime matrix, then complete Waves 1 and 5 early: core memory is only useful when it is captured and maintained automatically. Follow with Waves 2–4 by product need, and finish multimodal/surface parity and scale qualification in Waves 6–7. Keep each wave reviewable and independently releasable; do not begin by creating one plugin or table per taxonomy label.

