# Phoenix Advanced Agentic Memory — SurrealDB-Native Implementation Plan

> **Current delivery roadmap:** See [AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md](AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md) for the complete memory taxonomy, codebase gap assessment, v4 implementation waves, and acceptance gates. This file is an architecture/research design; its table names and query sketches must be reconciled against the current implementation before coding. The checkout's canonical memory records are in `memory_item`.

**Goal:** combine the canonical agentic-AI memory taxonomy (CoALA + the field's
cognitive architectures) with **SurrealDB 4's Agent Memory framework** (Eight Pillars,
tri-temporal model, MCP) and Phoenix's **already-existing memory systems** into one
advanced, SurrealDB-native memory architecture.

**Key finding from the research:** Phoenix already has ~85% of the taxonomy **as
plugins** — what's missing is not memory types but (a) a **canonical substrate** unifying
them, (b) the trust/reconciliation/corroboration pillars SurrealDB's framework adds, and
(c) pushing retrieval into the engine's **hybrid single-query** (v4).

> **Implementation note (canonical schema decision).** The schema sketches below
> name the canonical table `memory_record` with a 768-dimension inline embedding
> and `$auth`-based `PERMISSIONS`. The implementation deliberately **does not**
> create a second table: it extends the pre-existing `memory_item` table in place,
> additively and idempotently (`crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs`,
> the `agent-memory substrate` block and `SUBSTRATE_SCHEMA`). Rationale: a second
> canonical table would have been a parallel schema, would have broken every
> pre-substrate read, and would have contradicted the design rule at the top of
> the per-type plan. Concretely:
>
> * canonical record = `memory_item`; tenancy is `owner_id` + optional
>   `workspace` / `project`, fenced in Rust on every query (`PERMISSIONS NONE`
>   on the embedded SurrealKV engine, because `$auth` only binds against a
>   server session — the plan's own §7 open item);
> * embedding = 384 dimensions (`EMBEDDING_DIMENSION`, Phoenix's local
>   embedder), carried both on `memory_item.embedding` (HNSW) and on the
>   pre-existing derived `memory_vector` table so old reads keep working;
> * edges = `linked_to`, `recalled`, `uncertain_about`, `corroborated_by` tables
>   defined with `TYPE RELATION`, plus the pre-existing `memory_rel`;
> * the substrate write API is `phoenix_storage_surrealdb::memory_substrate::MemorySubstrate`.
>
> The rest of this document remains the design rationale; where it names
> `memory_record`, read `memory_item`. The per-type plan
> (`docs/MEMORY_TYPES_IMPLEMENTATION_PLAN.md`) carries the same note.

---

## 1. The canonical agentic memory taxonomy → Phoenix coverage matrix

| Memory type (taxonomy) | What it holds | Phoenix today | Gap |
|---|---|---|---|
| **Working memory** | the active context for the current task | `memory.cognition.working`, `context`, `context-management`, scratchpads | solid; lacks DB-backed share-across-agents |
| **Episodic** | verbatim experiences, what happened when | `journal`, `message-history`, `memory.cognition.capture`, retrospectives | verbatim + `source.span` tri-temporal stamping missing |
| **Semantic** | facts about the world/user ("favorite number is 42") | `memory.core` (typed records), `grounding`, `preferences` | no authoritative-vs-experiential trust split |
| **Procedural** | how to do things — skills, playbooks | `memory.cognition.skills`, `phoenix-skills`, skill-evolution | skills not stored as *executable memory rows* with success stats |
| **Prospective** | intentions — "do X when Y" | `memory.cognition.prospective`, scheduler/automations | retrieval-at-the-right-moment is scheduler-driven, not memory-driven |
| **Reflective** | synthesized insights from experience | `reflection`, `memory.cognition.reflection`, retrospectives, learning loop | reflections lack trust-lowering + provenance chains |
| **Metamemory** | memory about memory (what do I know / how sure) | `memory.cognition.metamemory`, `epistemic` beliefs | no persisted trace layer feeding the ranker |
| **Emotional / affect** | salience, valence weighting | `memory.cognition.affect` | not coupled to consolidation priority |
| **Social / theory-of-mind** | per-person models | `memory.cognition.theory_of_mind`, `profile` | not collective (multi-agent corroboration) |
| **Forgetting / decay** | Ebbinghaus-style decay, reinforcement | `decay`, `forgetting`, `consolidation` | decay runs per-plugin, not on a canonical record |
| **Hippocampal index** | HippoRAG-style associative index | `memory.cognition.hippo` | index not in SurrealDB graph edges |
| **Zettelkasten** | atomic linked notes | `memory.cognition.zettelkasten` | links not in `RELATE` edges |
| **Hierarchical summaries** | rolling summaries per level | `memory.cognition.hierarchy`, `summarization`, `compression` | summaries not tri-temporal |
| **GraphRAG / entity KG** | entity + relation knowledge graph | `graph-engine`, `codegraph`, `codeintel`, `memory.cognition.graph` | traversal in Rust, not in-engine |
| **Dreaming / sleep-time** | background reorganization | `memory.cognition.dream`, Letta-style `dream` | no changefeed-driven trigger |
| **Case-based** | past problem→solution reuse | retrospectives, `phoenix-decisions` reuse ring | not unified with episodic records |
| **Uncertainty / reconciliation** | explicit "we don't know" + conflicts | **MISSING** — plugins blend silently | **the biggest gap** (SurrealDB Pillar 3) |
| **Calibration** | confidence gating on every assertion | `epistemic`, `trust` partial | no write-floor refusal mechanism |
| **Collective / multi-agent** | corroboration with separate provenance | `consensus`, `swarm` partial | provenance is averaged, not kept separate |
| **Trace layer** | memory-about-memory (retrievals, decisions) | audit partially | not persisted as graph nodes feeding the ranker |

**Conclusion:** the taxonomy is ~85% present as separate plugins. The missing 15% is
exactly the **trust architecture** SurrealDB's framework contributes — and the missing
**substrate** that makes 25 plugins one memory.

---

## 2. The SurrealDB-native substrate (one graph, two streams, tri-temporal)

Adopt the **Agent Memory shape** natively (before/without buying the product — the
schema is documented and Phoenix's engine already speaks SurrealQL):

### 2.1 Canonical records (one table, pillar-encoded)

```surql
DEFINE TABLE memory_record SCHEMAFULL
  PERMISSIONS FOR select, create, update, delete
    WHERE owner = $auth.owner;

DEFINE FIELD content        ON TABLE memory_record TYPE string;          -- the fact/experience
DEFINE FIELD pillar         ON TABLE memory_record TYPE string;          -- authoritative|experiential|elaboration|reflection|consolidation
DEFINE FIELD category       ON TABLE memory_record TYPE string;          -- episodic|identity|knowledge|context|instructions|uncertainty
DEFINE FIELD source_kind    ON TABLE memory_record TYPE string;          -- document|turn|reflect|consolidation|elaboration
DEFINE FIELD source_ref     ON TABLE memory_record TYPE option<string>;  -- provenance pointer (thread/message/doc)
DEFINE FIELD source_span    ON TABLE memory_record TYPE option<string>;  -- verbatim span (episodic)
DEFINE FIELD confidence     ON TABLE memory_record TYPE float DEFAULT 0.6;  -- calibration
DEFINE FIELD trust          ON TABLE memory_record TYPE float DEFAULT 0.5;  -- stream trust weight
DEFINE FIELD asserted_at    ON TABLE memory_record TYPE string;          -- what was said, when
DEFINE FIELD valid_from     ON TABLE memory_record TYPE string;          -- what is true now (from)
DEFINE FIELD valid_until    ON TABLE memory_record TYPE option<string>;  -- what used to be true (until)
DEFINE FIELD supersedes     ON TABLE memory_record TYPE option<record>;  -- supersession chain
DEFINE FIELD state          ON TABLE memory_record TYPE string DEFAULT 'active';  -- active|superseded|forgotten|uncertain
DEFINE FIELD workspace      ON TABLE memory_record TYPE string DEFAULT 'local';
DEFINE FIELD project        ON TABLE memory_record TYPE string DEFAULT 'local';
DEFINE FIELD embedding      ON TABLE memory_record TYPE option<array<float>>;  -- HNSW
DEFINE INDEX memory_hnsw    ON TABLE memory_record COLUMNS embedding HNSW DIMENSION 768;
DEFINE INDEX memory_fts     ON TABLE memory_record COLUMNS content FULLTEXT ANALYZER memory_text_analyzer BM25;
DEFINE INDEX memory_owner   ON TABLE memory_record COLUMNS owner, workspace, project, state;
```

### 2.2 Associations as graph edges (replaces app-side link tables)

```surql
RELATE memory_record:->linked_to->memory_record
  SET kind = 'elaborates' | 'contradicts' | 'supports' | 'derives_from',
      confidence = 0.7, at = time::now();
RELATE person:->owns->memory_record;              -- per-human models (theory_of_mind)
RELATE session:->recalled->memory_record          -- THE TRACE LAYER: retrievals as nodes
  SET at = time::now(), query = $q, rank = $rank;
```

### 2.3 Tri-temporal + reconciliation (the missing pillars)

- **asserted_at** (what was said) vs **valid_from/valid_until** (true now / used to be) —
  every supersession chains via `supersedes` instead of last-write-wins.
- **Reconciliation**: when a new assertion conflicts with an active one (same subject,
  different content — detected by embedding similarity + entity match), write an
  **uncertainty record** (`category = 'uncertainty'`) linking both — never a silent blend.
- **Calibration gate**: writes below a confidence floor are refused into uncertainty
  instead of overwriting (the pillar Phoenix lacks entirely).
- **Collective**: corroborating records keep **separate provenance rows**; promotion to
  `authoritative` pillar happens only when distinct-agent corroboration crosses a
  policy threshold.

### 2.4 The lifecycle jobs — driven by CHANGEFEED (v4)

| Job | Trigger | What it does |
|---|---|---|
| **Consolidator** | changefeed on `memory_record` (n new experiential rows) | cluster repeated observations → one `consolidation` pillar belief (the "dark mode preference" pattern) |
| **Elaborator** | new record committed | background entity linking (`linked_to` edges to authoritative docs / entities) |
| **Reflector** | scheduled (cron source) or `POST /reflect` | synthesize insights from traced retrievals → `reflect` records, lower trust |
| **Dreamer** (sleep-time) | idle detection / daily cron | reorganize: merge duplicates, rebuild hierarchy summaries, run decay |
| **Forgetter** | decay policy | Ebbinghaus-style: `state → forgotten` when un-recalled past half-life; reinforcement (traces) resets half-life |

Every job is a **Phoenix plugin** reading changefeeds — no new infra.

---

## 3. Retrieval — SurrealDB 4's headline feature (one query)

```surql
SELECT
  id, content, pillar, category, confidence, trust, asserted_at,
  vector::similarity::cosine(embedding, $qvec)          AS semantic,     -- v4 similarity
  search::score(1)                                      AS lexical,      -- BM25
  (SELECT VALUE out FROM $parent.id->linked_to->memory_record
     WHERE state = 'active' LIMIT 5)                    AS associations, -- graph
  (SELECT COUNT() FROM $parent.id<-recalled<-session
     WHERE at > time::now() - 30d GROUP ALL)            AS reinforcement -- metamemory signal
FROM memory_record
WITH HNSW, INDEX memory_fts
WHERE owner = $owner AND workspace = $workspace AND project = $project
  AND state = 'active'
  AND (content @@ $qtext OR embedding <|20,256|> $qvec)
  AND (valid_until IS NONE OR valid_until > time::now())
ORDER BY DESC
  ( semantic * $w_v + lexical * $w_t + reinforcement * $w_r + confidence * $w_c )
LIMIT 20;
```

- One round-trip returns **semantic + lexical + graph + metamemory + trust-gated** hits —
  the plugins' individual strategies become **weight presets** on this query:
  - `hippo` → high graph weight, depth 2
  - `zettelkasten` → associations-first
  - `affect` → salience weighting via pillar/category priors
  - `prospective` → category = 'instructions' + valid_from window
  - `working` → category = 'context', last-N
- ⚠ **v4 semantics check (open item):** `vector::distance::cosine` returns **similarity**
  on v4 (identical ≈ 1) — the new `vector::similarity::cosine` helper makes the intent
  explicit; the recall blend from U2 must be re-signed when the pin moved (documented
  open item).

---

## 4. The MCP surface (agents use memory as tools)

Mirror SurrealDB Agent Memory's seven tools as Phoenix MCP tools, backed by the
substrate: `remember` (write with pillar/category), `recall` (hybrid query),
`context` (assembled working set for a task), `reflect` (scheduled synthesis),
`forget` (supersede/forgot, never delete — audit), `upload` (authoritative document
ingestion), `inspect` (provenance/trace inspection). Any MCP model — Phoenix's or
external — gets the same memory. This is also the **rig-surrealdb replacement** path:
memory recall/store as MCP tools instead of the v3-locked crate.

---

## 5. Consolidation of the existing 25+ plugins (no deletion, roles change)

| Existing layer | New role over the substrate |
|---|---|
| `memory.core` (typed records) | adapter → writes `memory_record` (semantic/knowledge) |
| `hippo`, `zettelkasten`, `graph` | weight presets + edge writers over `linked_to` |
| `working`, `context` | projection queries (category='context'), not owners |
| `hierarchy`, `summarization`, `compression` | consolidator outputs (pillar='consolidation') |
| `reflection`, retrospectives | reflect job + pillar='reflect' writers |
| `decay`, `forgetting` | forgetter job over `state`/half-lives |
| `epistemic`, `trust`, `calibration` | the confidence gate + trust weights |
| `consensus`, `swarm` | collective corroboration writers (separate provenance) |
| `reranker`, `search` | parameter presets on the hybrid query |
| `dream`, Letta-style | the dreamer job trigger |
| `grounding`, `repair` | reconciliation writers (uncertainty records) |
| `portable` | export/import of the substrate (Earth/multi-device later) |
| `metamemory` | reads the trace layer (`recalled` edges) |

**Rule (from the memory plan):** one canonical record owner (`memory_record`), plugins
become read/write *strategies* — no parallel schemas.

---

## 6. Roadmap

| Phase | Content | Exit gate |
|---|---|---|
| **M1 — Substrate** | `memory_record` table + edges + tri-temporal fields + PERMISSIONS + analyzers/HNSW; adapters from memory.core + journal | all new writes land in the substrate; old reads still work |
| **M2 — One-query recall** | hybrid query (§3) as `memory.recall`, cognition plugins re-wired as weight presets; v4 cosine-sign fix verified | one round-trip recall beats the multi-plugin path in a benchmark test |
| **M3 — Trust pillars** | reconciliation/uncertainty records, calibration gate, collective corroboration, trace layer | conflicting facts produce uncertainty (test); below-floor writes refused; corroboration visible in graph |
| **M4 — Lifecycle jobs** | consolidator/elaborator/reflector/dreamer/forgetter on CHANGEFEED + cron | consolidation produces a belief from repeated observations (test); decay forgets un-recalled rows |
| **M5 — MCP + parity** | the seven memory MCP tools; Agent-Memory-parity surface | external MCP client remembers/recalls against Phoenix |

---

## 7. Risks

- **Record-count growth**: 25 plugins → one table; keep `state` + `pillar` indexes and
  rely on v4's indexed projections (22×) — plus the forgetter as hygiene
- **Schema drift across 25 plugins**: adapters must be the only writers; gate with an
  arch-test (only the storage crate + adapters touch `memory_record`)
- **v4 cosine semantics**: similarity vs distance must be settled before M2 blending
  (open item from the U2 work)
- **Memory permissions on the embedded engine**: verify `PERMISSIONS` +
  `$auth` binding works on SurrealKV embedded (not just server mode) in M1
