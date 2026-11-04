# Graph Engineering in Phoenix — the Phoenix Graph Engine

*State of the art, a design, and the implementation shipped in this branch
(`feature/graph-engineering`).*

Graph engineering is the discipline of building knowledge **graphs as living
infrastructure**: ingesting text, extracting entities and relationships,
maintaining the structure over time (communities, ranks, temporal validity),
and answering questions by walking the graph instead of only matching keywords
or vectors. The retrieval side of that discipline is usually called GraphRAG;
the full discipline is wider — it covers construction, maintenance, and
querying as one lifecycle.

This document is the design record for Phoenix's implementation. It surveys
the leading open systems (all cloned under `graphrag-reference/`, untracked),
distills what each got right, and specifies the Phoenix Graph Engine (PGE):
a Rust, SurrealDB-native graph engineering subsystem that combines the best
mechanisms of each.

---

## 1. The state of the art (2026)

### 1.1 Microsoft GraphRAG (`graphrag-reference/graphrag`)

The reference implementation of "From Local to Global"
([arXiv:2404.16130](https://arxiv.org/abs/2404.16130)).

* **Indexing pipeline**: documents → text units (chunks) → LLM entity &
  relationship extraction (with *gleaning* passes — re-asking the model for
  anything missed) → graph accumulation (merged entities/edges with source
  unit tracking) → **hierarchical Leiden community detection** → community
  summaries ("community reports") per level → claim ("covariate") extraction.
* **Local search**: query entities (vector+fulltext match) → their 1-hop
  neighborhoods, source text units, and community context → LLM answer.
* **Global search**: map-reduce over community reports at a chosen level —
  each report contributes a partial answer point, reduced into one response.
* **DRIFT search**: seeds the search with community-report summaries (global),
  then expands each seed locally along graph edges — a hybrid that beats both
  pure modes on multi-hop questions.
* **LazyGraphRAG** (Microsoft, late 2024) defers expensive community-report
  generation until query time, indexing only the graph + lightweight
  navigational summaries, cutting indexing cost by ~99%.
* Dataflow docs: <https://microsoft.github.io/graphrag/index/default_dataflow/>

### 1.2 LightRAG (`graphrag-reference/lightrag`, HKUDS)

* **Dual-level retrieval**: the query is expanded into **high-level keywords**
  (themes) and **low-level keywords** (entities); local retrieval matches
  entities, global retrieval matches theme/relationship summaries.
* **Hybrid candidate generation**: entity vector search + keyword match, then
  graph expansion: matched entities → their edges (ranked by
  `degree + weight`) → source chunks (weighted polling, occurrence counts).
* **Incremental indexing**: `insert` mode re-extracts only new chunks and
  **merge-upserts** into existing nodes/edges (descriptions concatenated and
  deduplicated, source-chunk lists accumulated, weights bumped) — the graph is
  never rebuilt from scratch.
* Repo: <https://github.com/HKUDS/LightRAG>

### 1.3 HippoRAG and HippoRAG 2 (`osu-nlp-group/hipporag`)

Neurobiologically-inspired: OpenIE triples form a concept graph; retrieval
runs **Personalized PageRank (PPR)** seeded from query-matched concepts, and
passages are ranked by their association with the activated region —
multi-hop retrieval as *association*, not enumeration
([arXiv:2405.14831](https://arxiv.org/abs/2405.14831)). HippoRAG 2
([ICML 2025](https://icml.cc/virtual/2025/poster/45585)) embeds passages into
the graph itself so one PPR walk performs passage retrieval **and** fact
verification, achieving non-parametric continual learning ("From RAG to
Memory").

### 1.4 Graphiti / Zep (`graphrag-reference/graphiti`, getzep)

The leading **temporal** knowledge graph for agents:

* **Bi-temporal model**: every edge carries `valid_at`/`invalid_at` (domain
  time — when the fact became/stopped being true) *and* `created_at`/
  `expired_at` (system time — when Phoenix learned/invalidated it).
* **Edge invalidation**: when a new fact contradicts an old one, the old edge
  is not deleted; it is expired, so history remains queryable.
* **Episode provenance**: edges reference the source episodes (chunks) they
  were extracted from.
* **Layered search recipes**: per layer (nodes / edges / communities /
  episodes) a config of search methods (`bm25`, `cosine_similarity`, `bfs`)
  and rerankers (`rrf`, `mmr`, `cross_encoder`, `node_distance`,
  `episode_mentions`), composed into recipes like
  `COMBINED_HYBRID_SEARCH_CROSS_ENCODER`.
* Repo: <https://github.com/getzep/graphiti>

### 1.5 nano-graphrag (`graphrag-reference/nano-graphrag`)

A ~1000-line reimplementation of Microsoft GraphRAG — the clearest reference
for the algorithmic core: extraction with gleaning, Leiden communities,
community reports, local and global query contexts.

### 1.6 SurrealDB 3.x as the substrate

SurrealDB is the one store that natively provides *every* structure graph
engineering needs, which is why PGE stores everything in SurrealDB:

| Need | SurrealDB feature |
|---|---|
| Graph edges with properties | `DEFINE TABLE … TYPE RELATION IN … OUT …`, `RELATE` |
| Walking the graph | traversal operators `->`, `<-`, `<->`, multi-hop, edge filters `->(knows WHERE confidence > 0.9)->` |
| Keyword search | `FULLTEXT` index + BM25 (`search::score(n)`, `@@` operator) |
| Vector search | `HNSW` index + `<\|K,EF\|>` KNN operator |
| Hybrid fusion | `search::rrf([...], limit, 60)` **inside the database** |
| Recursive walks | idiom recursors `@.{1..N}`, `.{..}` (capped at depth 256) |
| Referential integrity | `REFERENCE … ON DELETE CASCADE` |
| Triggers / live views | `LIVE SELECT`, `CHANGEFEED` |
| Iterative algorithms | `DEFINE FUNCTION` (recursion allowed) or Rust-driven passes |

Docs: <https://surrealdb.com/docs/learn/data-models/graph/graph-traversal>,
<https://surrealdb.com/docs/reference/query-language/functions/database-functions/search>.

---

## 2. What Phoenix takes from each

| Mechanism | From | Where it lands in PGE |
|---|---|---|
| Entity/relation extraction with gleaning | GraphRAG | `extract` stage |
| Merge-upsert semantics (descriptions, source chunks, weights) | LightRAG | `merge` stage |
| Hierarchical communities + reports; local & global & DRIFT search | GraphRAG | `community`, `report`, `search` stages |
| Dual-level (entity/theme) candidate generation | LightRAG | `search::local` |
| Personalized PageRank association retrieval | HippoRAG 2 | `pagerank`, `search::ppr` |
| Bi-temporal edges + invalidation + episode provenance | Graphiti | data model, `temporal` stage |
| Layered search configs with pluggable rerankers | Graphiti | `search` recipes |
| Everything in one multi-model store, fusion in-DB | SurrealDB | whole storage layer |

---

## 3. Architecture

```
                        ┌────────────────────────────────────────────┐
   documents, messages  │  ingest: chunk → extract → merge → temporal │
   ────────────────────►│  → persist (SurrealDB)                     │
                        └───────────────┬────────────────────────────┘
                                        ▼
                        ┌────────────────────────────────────────────┐
                        │  analyze: degrees → pagerank → communities  │
                        │  (Leiden, hierarchical) → reports           │
                        └───────────────┬────────────────────────────┘
                                        ▼
        ┌───────────────┬───────────────┼───────────────┬───────────────┐
        ▼               ▼               ▼               ▼               ▼
   search::local   search::global  search::drift   search::ppr    timeline
   (entities →     (community     (global seed,   (PPR over       (bi-temporal
    edges → chunks) map-reduce)     local walk)    the graph)      history)
        └───────────────┴───────────────┼───────────────┴───────────────┘
                                        ▼
                        context bundle (entities, relations, claims,
                        chunks, communities, trace) → agent / LLM
```

**Crate layout** (follows Phoenix's storage rule — SurrealDB is the only store):

* `crates/platform/storage/phoenix-storage-surrealdb` — the schema (`schema.rs`, the single
  place tables are declared) and `graph_repository.rs`, the typed SurrealQL
  operations. Hybrid candidate queries run **inside** the database
  (`search::rrf` of BM25 + KNN), so only fused results cross the wire.
* `crates/phoenix-graphrag` — the intelligence: chunking, extraction
  (LLM + offline heuristic), merge semantics, temporal reasoning, Leiden
  communities, PageRank/PPR, community reports, the four search modes, and
  the `GraphEngine` facade.
* `crates/hosts/phoenix-api` — `/api/graph/*` routes.

**Pluggable providers**: extraction and report narration go through two small
traits (`GraphLlm`, `Embedder` from `phoenix-models`). A rule-based
`HeuristicExtractor` and a deterministic hashing embedder ship in the crate,
so the engine works fully offline and is testable without any provider; the
server wires real providers when they are configured.

---

## 4. Data model (SurrealQL, all in `schema.rs`)

The "vector apart from record" rule of the existing schema applies: records
are authoritative; embeddings live in derived `*_vec` tables so an embedding
model can be replaced without touching a record. All vectors are 384-dim,
HNSW, COSINE — matching `EMBEDDING_DIMENSION`.

| Table | Kind | Purpose |
|---|---|---|
| `graph_document` | record | an ingested source; status, hash, counters |
| `graph_chunk` | record | a text unit; ordinal, text, tokens; BM25 index |
| `graph_chunk_vec` | record | embedding of the chunk text; HNSW |
| `graph_entity` | record | a node; normalized name (unique per workspace), type, description, degree, pagerank, community; BM25 over name+description |
| `graph_entity_vec` | record | embedding of name+description; HNSW |
| `graph_rel` | **relation** `graph_entity → graph_entity` | an edge; predicate, fact sentence, weight, confidence, **bi-temporal fields**, source chunk ids; BM25 over fact |
| `graph_rel_vec` | record | embedding of the fact sentence; HNSW |
| `graph_claim` | record | a GraphRAG covariate: subject/predicate/object with type & status |
| `graph_mentions` | **relation** `graph_chunk → graph_entity` | episode provenance: which chunk mentions which entity |
| `graph_community` | record | a Leiden community: level, parent, title, report; BM25 |
| `graph_member` | **relation** `graph_community → graph_entity` | membership |
| `graph_query_trace` | record | retrieval audit: mode, query, candidates, duration |

Bi-temporal fields on `graph_rel`: `valid_at`, `invalid_at` (domain time),
`expired_at` (system invalidation), `created_at`. A contradiction expires the
old edge rather than deleting it, so `timeline` queries can replay history.

---

## 5. The algorithms

### 5.1 Chunking
Word-count-based windows (a tokenizer-free token approximation) with overlap
and paragraph-boundary preference — the LightRAG default shape
(`chunk_size` 1200 tokens, `overlap` 100).

### 5.2 Extraction
* `LlmExtractor` — the GraphRAG/LightRAG prompt shape: entities with type +
  description, relationships with predicate + fact + confidence; one gleaning
  pass; JSON parsed defensively.
* `HeuristicExtractor` (offline default) — capitalized-phrase entity
  candidates (stopword-filtered, acronym-aware), sentence-scoped co-occurrence
  relations whose fact is the containing sentence, claim mining from
  copular/modal patterns. Good enough to build a real graph with zero
  providers; the LLM path replaces it when configured.

### 5.3 Merge-upsert (LightRAG semantics)
Entities are keyed by workspace + normalized name. On re-extraction:
descriptions are deduplicated and appended, source chunk lists accumulate,
`source_count`/degree counters bump, weights add. Edges are keyed by
`(in, out, predicate)` with the same accumulation. No rebuild, ever.

### 5.4 Temporal reasoning (Graphiti semantics)
Facts carry domain validity and system validity. When a new relation arrives
with the same `(subject, predicate, object)` and a contradictory polarity,
the previous edge is expired (`expired_at = now`), and both remain readable;
`as_of` queries filter on the bi-temporal columns. Time is parsed from the
text heuristically (year patterns) when no explicit time is given.

### 5.5 Communities (Leiden-style, pure Rust)
Two phases, iterated: fast label propagation to get a partition, then
modularity-guided local moving until no single-node move increases modularity
(the Leiden guarantee against badly-connected communities, minus the
refinement phase, which label propagation largely subsumes at these graph
sizes). The result is one community level; the graph is then contracted
(communities → super-nodes) and the process repeats to build a hierarchy
(level 0 = finest). Reports are generated per community: a structural summary
(top entities, predicates, facts, statistics) always; an LLM narrative when a
provider is configured.

### 5.6 PageRank and Personalized PageRank
Classic power iteration (damping 0.85, ε 1e-6, ≤100 passes) over the edge
graph pulled from SurrealDB; stored back onto `graph_entity.pagerank`.
`search::ppr` seeds from query-matched entities (hybrid BM25+KNN+RRF seeds),
runs weighted-reset PPR, and ranks entities, incident edges, and their source
chunks by activation — HippoRAG 2's association retrieval without leaving
Rust.

### 5.7 Search modes

| Mode | Flow |
|---|---|
| `local` | hybrid seeds (BM25 + HNSW on entities, fused in-DB by `search::rrf`) → 1–2 hop edges via traversal → chunks by mention weight → RRF fusion → context bundle |
| `global` | community reports at a level (BM25 vs query) → map: per-report relevance → reduce: top reports + their key entities |
| `drift` | global seeds (top reports) → local expansion per seed (entity hybrid + 1-hop walk) → fused |
| `ppr` | hybrid seeds → Personalized PageRank → top activated entities/edges/chunks |
| `timeline` | entity history: valid-time intervals of incident edges, contradictions exposed |

Every query records a `graph_query_trace` — the audit rule from the memory
store applies: a search that can lie about what was considered is broken.

---

## 6. API surface (`/api/graph/*`)

| Route | Method | Purpose |
|---|---|---|
| `/api/graph/ingest` | POST | ingest `{text, title, source_kind, source_ref, workspace}` → report |
| `/api/graph/query` | POST | `{query, mode, top_k, level, as_of}` → context bundle + trace |
| `/api/graph/analyze` | POST | recompute degrees, PageRank, communities, reports |
| `/api/graph/stats` | GET | documents, chunks, entities, edges, communities per level |
| `/api/graph/entities` | GET | list/search entities |
| `/api/graph/entities/{id}` | GET | entity detail: neighbors, memberships, timeline |
| `/api/graph/communities` | GET | the hierarchy with reports |
| `/api/graph/health` | GET | engine + datastore check |

The engine opens its own SurrealDB datastore when the primary engine is
SQLite (default path `phoenix.graph.surrealdb/`), or reuses the primary
engine when SurrealDB is already selected — SurrealDB is always the graph
store.

---

## 7. References

* Microsoft GraphRAG — <https://github.com/microsoft/graphrag>, dataflow
  <https://microsoft.github.io/graphrag/index/default_dataflow>, paper
  <https://arxiv.org/abs/2404.16130>
* LightRAG — <https://github.com/HKUDS/LightRAG>
* HippoRAG — <https://github.com/osu-nlp-group/hipporag>,
  <https://arxiv.org/abs/2405.14831>; HippoRAG 2 (ICML 2025)
  <https://icml.cc/virtual/2025/poster/45585>
* Graphiti / Zep — <https://github.com/getzep/graphiti>
* nano-graphrag — <https://github.com/gusye1234/nano-graphrag>
* SurrealDB graph docs —
  <https://surrealdb.com/docs/learn/data-models/graph/graph-traversal>,
  search functions <https://surrealdb.com/docs/reference/query-language/functions/database-functions/search>,
  hybrid search <https://surrealdb.com/docs/learn/data-models/vector-search/hybrid-search>
* Local reference checkouts (untracked): `graphrag-reference/{graphrag,lightrag,graphiti,nano-graphrag}`
