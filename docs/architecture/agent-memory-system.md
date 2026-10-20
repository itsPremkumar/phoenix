# The agent-memory system

Phoenix implements the full set of agent-memory types in **one record store**. There is
no service per memory category, no database per category, and no second id space. A
record's *type* says how it should be read, retained and budgeted; its *scope* says who
may read it.

This document describes what the system does, why it is built this way, and — just as
importantly — what it does not do yet.

---

## 1. The taxonomy

`phoenix_memory::MemoryType` is the taxonomy. It has 24 members in four layers.

### The cognitive tiers

The CoALA framework's five tiers, formalized for language-model agents:

| Type | What it holds | Retention | Default confidence |
|---|---|---|---|
| `working` | In-context scratch state for the task being worked on | 1 day | 0.50 |
| `episodic` | A specific past event, with the trace that produced it | 180 days | 0.70 |
| `semantic` | A fact distilled from one or more episodes | 10 years | 0.50 |
| `procedural` | A learned procedure: how to do a recurring thing | 10 years | 0.50 |
| `prospective` | An intention the system has not carried out yet | 30 days | 0.50 |

### The time horizons

`short_term` (7 days, decays fast) and `long_term` (10 years, consolidated). These are
axes that cut across the tiers: a short-term record is one that has not yet earned its
way into a tier, and a long-term record is one that has.

### The content classes

Alpha's specification calls these out explicitly, and Phoenix implements each as a
distinct type so that each gets its own retention and its own share of the context
budget:

`conversational`, `summary`, `goal`, `task`, `preference`, `project`, `workspace`,
`agent`, `shared`, `knowledge`, `temporal`, `event`.

### The meta classes

- `sensory` — a raw, unprocessed input buffer. It decays within a day and is never
  treated as knowledge.
- `parametric` — a compact, always-present profile. This is Phoenix's stand-in for the
  knowledge that lives "in the weights" of a model: a small, deterministic digest that
  is in scope on every turn rather than retrieved on demand.
- `reflective` — a note the agent wrote about its own reasoning.

### The legacy classes

`note` and `declarative` are the two values the original flat memory store wrote. They
are kept in the taxonomy so that every historical row still parses, and an unknown type
is **rejected** rather than silently coerced — a memory whose type cannot be read has
no defined lifecycle.

---

## 2. The storage model

One table holds the records: `memory_items`. The typed-record columns were added by
migration `0027_typed_agent_memory.sql` rather than by a second table, so a record can
never be half-written to one store and half to another.

| Column | Purpose |
|---|---|
| `kind` | The taxonomy type |
| `memory_key` | A stable key inside the scope |
| `provenance` | The chain of sources that produced the record, as JSON |
| `state` | `active` / `superseded` / `refuted` / `expired` / `deleted` |
| `importance` | How much the record matters, independent of current relevance |
| `uncertainty` | How unsure the system is, in `[0, 1]` |
| `valid_from` / `valid_to` | When the record was true |
| `observed_at` | When the system learned it |
| `accessed_at` / `access_count` | Recency and frequency signals |
| `embedding` / `embedding_dim` / `embedding_model` | The vector for semantic retrieval |

Around that table sit five tables that are genuinely *not* records:

- `memory_fts` — the FTS5 index for the lexical half of retrieval.
- `memory_relations` — the knowledge graph: typed, weighted edges between records.
- `memory_preferences` — user preferences, with a sensitivity and a consent column.
- `memory_summaries` — compressed context standing in for turns no longer kept.
- `memory_conflicts` — detected contradictions, awaiting an operator's decision.
- `memory_lifecycle` — the per-type retention policy.

The five structured cognitive tiers from migration `0017` remain in place. They are the
*projections* of the tiers that need extra structure, and the existing tier API keeps
working unchanged.

---

## 3. Writing a record

`MemoryService::write` is the typed write path. Every field is optional except the
content, so a caller that only knows "this is a fact" does not have to invent a
retention window: the type's policy fills it in.

The write path enforces four rules:

1. **Deduplication.** A live record with the same content hash in the same scope and
   type is returned instead of a second copy being stored. The existing record's access
   counter is bumped.
2. **Keyed slots update in place.** Only the types whose key names a *slot* — `working`,
   `short_term`, `sensory` — are overwritten. A fact's key names its *subject*
   ("the database engine"), and two statements about the same subject must stay two
   records, because collapsing them would hide a contradiction instead of surfacing it.
3. **Provenance is required for factual types.** `semantic`, `temporal`, `knowledge`,
   `procedural` and `long_term` may not be written without a source. An uncertain
   inference must not become a permanent fact without a trace.
4. **Bounds.** Content ≤ 32 KiB, scope ≤ 128 bytes, ≤ 32 tags of ≤ 64 bytes each, and
   every score finite and in `[0, 1]`.

A record and its full-text index entry are written in one transaction. A record that
exists but cannot be found by keyword search is a silent hole in the memory.

---

## 4. Retrieval: two halves, fused

A keyword index alone fails on paraphrase. A vector index alone fails on rare
identifiers, error codes and file paths. Phoenix retrieves from both and fuses the two
rankings with **Reciprocal Rank Fusion**.

RRF combines *rankings*, not scores, which matters: a BM25 score and a cosine
similarity are not comparable quantities, and any scheme that adds them lets one
silently dominate. RRF gives each list a rank-based contribution,
`weight / (60 + rank)`, and the weights are explicit.

```
fusion(record) = Σ_over_lists  weight_list / (60 + rank_in_list)
```

The fused score is normalized against the best candidate, then blended with the
record's own signals — importance, confidence, salience, recency and uncertainty:

```
score = normalized_fusion * (1 - signal_weight) + signal * signal_weight
```

Only live records are eligible, and a recall may be restricted to a set of types.

### The embedder

The `Embedder` trait is the seam. Phoenix ships a **local embedder**
(`HashingEmbedder`) that hashes word and character-trigram features into a fixed-width
vector and normalizes it. It needs no API key, no network and no GPU, so hybrid
retrieval works out of the box. It is not a language model: it captures lexical overlap
well and paraphrase poorly. A real embedding provider replaces it when one is
configured (`[memory] embedding_provider`).

### The reranker

`Reranker` is a separate seam above the fusion. The default keeps the fused order;
`TrustReranker` promotes the records the model is most likely to trust, using the
record's own confidence and uncertainty — but it can never move a record past one the
retrieval never found.

---

## 5. Context budgeting

A context window is a budget, not a bucket. Three mechanisms decide what the agent
holds right now.

**Budget allocation.** The byte budget is divided between the memory types that
actually produced hits, weighted by how much each type should be trusted in a prompt.
`parametric` and `preference` weigh highest; `sensory` weighs lowest. A type with no
hits claims nothing.

**Compression.** A record that does not fit is shortened at a sentence end, then a
clause separator, then a space, and only then at a character boundary. A cut record is
marked with an ellipsis so the model can tell it saw a fragment.

**The standing profile.** A small, always-present digest built from the highest-
importance long-lived records: `parametric`, `preference`, `semantic`, `procedural` and
`long_term`. It costs a small, bounded number of tokens on every turn.

### What goes into a turn

`AgentRunner::recall_context` assembles three blocks, in this order:

1. the **standing profile** — the parametric digest;
2. the **stated preferences** — what the user asked to be treated like;
3. the **retrieved records** — hybrid retrieval, compressed to fit what is left.

Every block is untrusted data. None of it is policy, and none of it is permission. The
system prompt says so explicitly, and the block prefixes repeat it.

---

## 6. Consolidation

A memory system that only ever writes is a log, not a memory. One consolidation pass
does five things.

**Expiry.** A record past its retention window is *marked* `expired`, not deleted. Its
provenance survives, and its id still resolves.

**Deduplication.** Records that share a content hash are merged.

**Promotion — episodes into facts.** Two or more strong episodes about the same subject
become one semantic record whose provenance lists the episodes it came from, plus a
`derived_from` edge for each. The fact points back at its evidence.

**Promotion — transient into long-term.** A short-term or working record that is both
salient and has been *used* at least once is promoted to long-term memory, and the
original is marked `superseded` rather than deleted.

**Conflict detection.** Two live records about the same subject whose contents overlap
less than the conflict threshold are a contradiction candidate. The detection is
deliberately conservative and explainable: overlap is measured on the significant words
of the two records, and a negation in one of them raises the conflict.

A conflict is **never resolved automatically**. The agent that resolves its own
contradictions by picking the newer one is an agent that can quietly rewrite history.
Phoenix records the conflict, surfaces it in the API and the CLI, and leaves the
decision to the operator:

```powershell
phoenix memory conflicts
phoenix memory resolve <conflict-id> --keep <id> --refute <id> --resolution "the user confirmed it"
```

Resolving refutes one record and keeps the other; both remain readable.

---

## 7. Privacy

A preference is not an ordinary record. It is something a person said about how they
want to be treated, so it carries two extra pieces of policy.

**Sensitivity** decides what may leave the machine:

| Sensitivity | Behaviour |
|---|---|
| `public` | Safe to share with anyone |
| `normal` | Safe to share inside the workspace |
| `private` | Only for the owner of the scope it lives in |
| `secret` | Never leaves the local machine automatically |

**Consent** decides whether the record may be used at all: `granted`, `withheld` or
`revoked`. A preference whose consent was withheld or revoked is kept for audit but is
never applied.

Both controls are enforced on the **read** path, not only on the write path. Storing a
secret and then leaking it through a recall is the failure mode this design exists to
prevent. `PreferenceService::shared_context_block` is what leaves the machine;
`context_block` is the owner's own agent talking to itself.

---

## 8. The knowledge graph

Records are linked by typed, weighted edges: `derived_from`, `supports`, `contradicts`,
`supersedes`, `relates_to`, `part_of`, `causes`. The walk is bounded in breadth and
depth — a memory system that can follow an unbounded graph is a memory system that can
hang. `MemoryService::related` follows only the traversable edge kinds
(`derived_from`, `supports`, `relates_to`, `part_of`).

---

## 9. Configuration

```toml
[memory]
retrieval_enabled = true
retrieval_limit = 4
context_budget_bytes = 4096
retention_days = 90
hybrid_search = true            # fuse the keyword and vector rankings
local_embedder = true           # the built-in embedder needs no API key
parametric_budget_bytes = 1024  # the standing profile
preference_budget_bytes = 512   # the stated preferences
conflict_detection = true
record_episodes = true          # a completed turn becomes an episode
consolidation_enabled = false
consolidation_interval_hours = 24
max_items_per_type = 0          # zero is unbounded
```

`phoenix features` reports the effective state of each of these.

---

## 10. The operator surfaces

### HTTP

| Route | What it does |
|---|---|
| `GET /api/memory/types` | The taxonomy, with each type's policy |
| `GET /api/memory/overview` | The live record count per type |
| `GET/POST /api/memory/records` | List and write typed records |
| `GET/DELETE /api/memory/records/{id}` | Read and remove one record |
| `POST /api/memory/records/{id}/invalidate` | Mark a record superseded, refuted, expired or deleted |
| `POST /api/memory/recall` | Hybrid recall, with a bounded context block |
| `GET/POST /api/memory/preferences` | Read and record preferences |
| `DELETE /api/memory/preferences/{id}` | Withdraw a preference |
| `GET/POST /api/memory/relations` | Read and create knowledge-graph edges |
| `GET /api/memory/summaries` | The compressed-context summaries |
| `GET /api/memory/conflicts` | The open contradictions |
| `POST /api/memory/conflicts/{id}/resolve` | Resolve a contradiction |
| `POST /api/memory/consolidate` | Run one consolidation pass |

### The CLI

```powershell
phoenix memory types                      # the taxonomy and each type's policy
phoenix memory list --scope workspace --type semantic
phoenix memory recall "how do we deploy"  # hybrid retrieval
phoenix memory overview
phoenix memory preferences list
phoenix memory preferences set response_style concise --sensitivity private
phoenix memory graph <record-id>
phoenix memory conflicts
phoenix memory resolve <conflict-id> --keep <id> --refute <id>
phoenix memory consolidate
phoenix memory export --scope workspace > memory-backup.json
phoenix memory import memory-backup.json
```

### The agent's tools

`memory_read` (hybrid retrieval, optionally restricted to one type), `memory_write`
(typed, with a source for factual types), `memory_forget` (a withdrawal that keeps the
provenance) and `memory_preference` (read or record how the user wants to be treated).

---

## 11. What is not implemented yet

These are the honest gaps. None of them is hidden behind a working-looking API.

- **No external embedding provider.** The `Embedder` trait is the seam and the local
  embedder fills it, but no provider implementation (OpenAI, Ollama, Gemini) is wired
  yet, and `[memory] embedding_provider` is still unread.
- **The consolidation pipeline is not scheduled.** It is opt-in, run by hand with
  `phoenix memory consolidate`. `phoenix-runtime` still has no memory lifecycle task.
- **Conflict detection is a heuristic.** It compares significant words and looks for a
  negation. It finds the obvious contradictions and misses the subtle ones. A model
  based detector is the obvious next step.
- **Summaries are stored, not generated.** The summary table and its API exist, and
  the agent can record one, but no pass yet compacts a conversation into one
  automatically.
- **Multi-agent memory is a scope, not a protocol.** `shared` is a type and a scope;
  there is no replication, conflict resolution or consensus between agents yet.
- **The knowledge graph is written but not mined.** Edges are created by consolidation
  and by the API; there is no automatic edge discovery from content.
- **Retrieval quality is not benchmarked.** The Alpha specification asks for
  benchmarks of retrieval quality, latency, storage usage and memory growth. Phoenix
  measures none of these yet, so the ranking constants (the RRF `k`, the conflict
  threshold, the context weights) are reasoned defaults, not measured ones.
