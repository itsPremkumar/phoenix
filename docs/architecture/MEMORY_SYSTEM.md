# Memory system

## Overview and purpose

Phoenix memory is a durable, owner-scoped store of agent memory in SurrealDB
with a hybrid retrieval pipeline, consolidation, decay, expiration and
archiving. It is implemented across 13 plugin crates under
`crates/plugins/memory/` plus the storage substrate in
`crates/platform/storage/phoenix-storage-memory-records` and
`phoenix-storage-contracts`.

## Responsibilities

- Persist memory items, vectors, relations, traces, proposals, conflicts and
  consolidation records.
- Retrieve relevant memory for an agent turn within a byte budget.
- Consolidate repeated observations into beliefs.
- Apply retention, decay, expiration and archiving.
- Isolate memory per owner, workspace, agent and scope.

## Source directories and crates

| Crate | Path | Role |
|---|---|---|
| `phoenix-memory` | `crates/plugins/memory/phoenix-memory` | Aggregator over the memory sub-crates |
| `phoenix-memory-types` | `.../phoenix-memory-types` | Memory types, tiers, policies, embedder selection |
| `phoenix-memory-service` | `.../phoenix-memory-service` | Lifecycle jobs, decay, write service |
| `phoenix-memory-retrieval` | `.../phoenix-memory-retrieval` | Retrieval presets and adaptive bandit |
| `phoenix-memory-cognition-engine` | `.../phoenix-memory-cognition-engine` | Cognition engine |
| `phoenix-memory-cognition` | `.../phoenix-memory-cognition` | Cognition/lifecycle modules |
| `phoenix-memory-letta` | `.../phoenix-memory-letta` | Letta-style memory layer |
| `phoenix-memory-brain` | `.../phoenix-memory-brain` | Brain files and safety primitives |
| `phoenix-memory-support` | `.../phoenix-memory-support` | Shared adapters, backup/restore bundle |
| `phoenix-journal` | `.../phoenix-journal` | Work journal and task receipts |
| `phoenix-graph-engine` | `.../phoenix-graph-engine` | Graph RAG (HippoRAG, PPR, community summaries) |
| `phoenix-codegraph` | `.../phoenix-codegraph` | Code graph extraction |
| `phoenix-session-format` | `.../phoenix-session-format` | Versioned session documents |

## Memory taxonomy (what actually exists)

- **24 `MemoryType` variants**: working, episodic, semantic, procedural,
  prospective, short_term, long_term, conversational, summary, goal, task,
  preference, project, workspace, agent, shared, knowledge, temporal, event,
  sensory, parametric, reflective, note, declarative
  (`phoenix-memory-types/src/types.rs:5-35`).
- Mapped to **5 cognitive tiers** (working, episodic, semantic, procedural,
  prospective) with per-type retention, confidence, salience, importance,
  decay and context weights (`types.rs:101-232`).
- **5 substrate pillars**: authoritative, experiential, elaboration,
  reflection, consolidation.
- **9 categories** and **10 states** (active, dormant, superseded, refuted,
  expired, archived, candidate, uncertain, forgotten, derived).

## Retrieval pipeline

```mermaid
flowchart LR
  Q[query] --> LEX[BM25 lexical]
  Q --> VEC[HNSW KNN]
  Q --> GRAPH[graph hops]
  LEX --> BLEND[in-process blend]
  VEC --> BLEND
  GRAPH --> BLEND
  TRACES[recent recall traces] --> BLEND
  BLEND --> RANK[confidence/trust prior + reinforcement]
  RANK --> OUT[top-k within context budget]
```

- Substrate recall executes lexical + vector + graph-hop SurrealQL, then
  blends in process with normalized weights (`memory_substrate.rs:2260-2451`).
- The memory repository variant uses server-side reciprocal-rank fusion
  (`search::rrf`) and writes a recall trace per call (`memory.rs:1228-1396`).
- Scenario presets and a UCB1 adaptive bandit select strategies
  (`phoenix-memory-retrieval/src/strategies.rs:351-616`), persisted in
  `memory_bandit`.

## Consolidation, expiration and forgetting

- Lifecycle pass: due intentions → dream → consolidation → forgetting →
  elaboration → grounded reflection, with a two-phase watermark
  (`phoenix-memory-service/src/lifecycle_jobs/runner.rs:183-433`).
- Consolidation groups active experiential rows by `about`, requires ≥2
  observations and writes a belief with mean confidence and a corroboration
  boost (`consolidator.rs:49-106`).
- Expiration comes from the retention policy at write time; expired rows are
  transitioned and bounded-deleted; an archive table preserves history.
- Exponential decay profiles live in `phoenix-memory-service/src/decay.rs`.

## Embeddings

The default embedder is **deterministic token hashing**, not semantic
embedding (`HashingEmbedding`, 384-d FNV-1a,
`phoenix-storage-contracts/src/support/hashing_embedding.rs:26-63`). A real
provider embedder is used only when `memory.embedding_provider` is configured
through `phoenix-models`; otherwise vector recall is disabled or hashing is
used with an explicit warning (`phoenix-memory-types/src/embedder.rs:51-90`).

## Isolation

Every table carries `owner_id`; memory rows add `workspace`, `agent_id` and
`scope`. Repositories are scoped with `scoped_to`. Production connects as
root, so table permissions are defense-in-depth; application-level owner
scoping is the actual isolation mechanism.

## Storage

Tables include `memory_item` (the unified record with 24 allowed types,
bi-temporal fields, computed `search_text`), `memory_vector`, `memory_rel`,
`memory_recall_trace`, `memory_proposal`, `memory_conflict`,
`memory_consolidation`, plus typed `memory_{episodic,semantic,procedural,
working,prospective}` tables. Vector indexes are HNSW (384 dimensions,
cosine) on memory and graph tables; full-text indexes use BM25 analyzers.

## Testing

Memory crates carry roughly: cognition-engine 104, Letta 77, brain 42,
memory-service 48, support 20, retrieval 19, cognition 14, types 4,
`phoenix-memory` 7, journal 3, session-format 8, codegraph 12, graph-engine 91
own (+144 vendored Swiftide). Many DB-backed tests live in unwired files under
`tests/` and therefore do not run.

## Current limitations

- Default embeddings are non-semantic.
- Multiple independent SurrealDB connection factories exist (Letta has its own
  config/engine) instead of one shared engine.
- 140 `unavailable()` compat operations remain in the storage facade.
- Large amounts of memory test code are orphaned (not registered as Cargo test
  targets).

## Related documentation

- [`SURREALDB_ARCHITECTURE.md`](SURREALDB_ARCHITECTURE.md)
- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`../user/MEMORY_MANAGEMENT.md`](../user/MEMORY_MANAGEMENT.md)
