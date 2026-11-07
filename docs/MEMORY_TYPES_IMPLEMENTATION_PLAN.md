# Phoenix — Full Agentic Memory Implementation Plan (per memory type)

**Goal:** implement **every important agentic memory type** in Phoenix on the SurrealDB 4
substrate — concretely, type by type: storage shape, write path, read path, the existing
Phoenix plugin that becomes its strategy, the SurrealDB features used, and the exit gate.

**Foundation (already spec'd in `docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2):** one
canonical table `memory_record` (content, pillar, category, source_kind/source_ref/
source_span, confidence/trust, asserted_at/valid_from/valid_until, supersedes, state,
owner/workspace/project, embedding HNSW + BM25 FTS) + `RELATE` edges (`linked_to`,
`recalled` trace edges) + owner `PERMISSIONS`. Everything below builds on it.

> **Implementation note (canonical schema decision).** `memory_record` is the
> *design sketch*, not a table that exists. The implementation keeps exactly one
> canonical record — the **pre-existing `memory_item` table**, extended in place —
> so the "no parallel schemas" rule below holds and every pre-substrate read
> keeps working. The substrate fields (`pillar`, `category`, `trust`,
> `asserted_at`, `valid_until`, `supersedes`, `about`, `source_span`,
> `trigger_when`, `steps`, `level`, `covers`, `predicate`, `object`,
> `tags`, `summary`, inline 384-dim `embedding` with HNSW) are added with
> `IF NOT EXISTS`; the state enum is widened with `uncertain`, `forgotten` and
> `derived`. Edges live in `linked_to`, `recalled`, `uncertain_about` and
> `corroborated_by` relation tables. Owner scoping is `owner_id` enforced in the
> storage crate on every query, because `$auth` PERMISSIONS do not bind on the
> embedded SurrealKV engine (§8 risk). The durable write API is
> `phoenix_storage_surrealdb::memory_substrate::MemorySubstrate`; the six
> lifecycle jobs reach it through the single `lifecycle_jobs::bridge` adapter.
> Wherever this document says `memory_record`, read `memory_item`.

**Design rule:** the substrate is the only owner of durable memory rows. Existing
plugins (`memory.cognition.*`) become **strategies** — weight presets, writers, and jobs
over the substrate. No parallel schemas.

---

## Wave 1 — The four core pillars (the agent cannot work without these)

### W1.1 — Working memory
- **Holds:** the active context for the current task (open thread, in-flight plan, recent tool results).
- **Storage:** `category = 'context'` records + the existing in-prompt assembly; TTL short (`valid_until = now + session`).
- **Write path:** every turn writes a rolling context record; superseded each turn (tri-temporal chain).
- **Read path:** hybrid query preset `{category: 'context', order: recency, limit: N}` — no vector needed.
- **Strategy plugin:** `phoenix.cognition.working` + `context` (become the preset owner).
- **SurrealDB features:** record ranges by `created_at`, supersession chains.
- **Gate:** a new turn's context record supersedes the previous one; retrieval returns only the latest.

### W1.2 — Episodic memory
- **Holds:** verbatim experiences — turns, tool calls, session events, with order and provenance.
- **Storage:** `category = 'episodic'`, `source_kind = 'turn'`, `source_span` = verbatim text,
  `asserted_at` = event time; journal/message-history become writers into the substrate.
- **Write path:** changefeed/adapter from `phoenix-journal` + thread transcripts; episodic rows are
  **written once, never edited** (immutability is the point).
- **Read path:** time-window queries + hybrid recall; anaphora preserved via `source_span`.
- **Strategy plugin:** `phoenix.cognition.capture` + `phoenix-journal` writers.
- **SurrealDB features:** time-range queries, BM25 over episodic text, HNSW on embeddings.
- **Gate:** "what happened on Tuesday" returns the verbatim span with source thread/message links.

### W1.3 — Semantic memory
- **Holds:** distilled facts about the world/user ("favorite number is 42", "Postgres runs on 5432").
- **Storage:** `category = 'knowledge'`, pillar = `experiential` (from conversation) or
  `authoritative` (from uploaded docs via `memory_upload`); `about` = subject key
  (entity/user/concept) for reconciliation matching.
- **Write path:** explicit `remember`, extraction from episodes (the consolidator), doc ingestion.
- **Read path:** hybrid recall (vector + BM25 + graph), `about`-keyed lookups.
- **Strategy plugin:** `memory.core` typed-record adapter + `grounding`/`preferences` writers.
- **SurrealDB features:** BM25 + HNSW + entity `about` index; tri-temporal supersession.
- **Gate:** fact conflict produces a reconciliation (uncertainty) record — never a silent blend;
  "favorite number" changes create a supersession chain with both values visible.

### W1.4 — Procedural memory
- **Holds:** validated how-to knowledge — skills, playbooks, tool sequences, with success stats.
- **Storage:** `category = 'procedural'` records: steps (JSON), `success_count`, `fail_count`,
  `last_used`, linked artifacts; skill library = the index over them.
- **Write path:** skill-evolution writes promoted candidates; each run updates the stats
  (reinforcement traces); failed procedures lose confidence (calibration).
- **Read path:** retrieval by task description (hybrid) + exact-name lookup; the agent
  loads the top procedure and follows it (Voyager-style skill library).
- **Strategy plugin:** `phoenix.cognition.skills` + `phoenix-skill-evolution` writers.
- **SurrealDB features:** HNSW on the task-description embedding; counters via `UPDATE … SET success_count += 1`.
- **Gate:** a procedure that failed `N` consecutive times drops below the retrieval floor;
  a validated one ranks first for its task class.

---

## Wave 2 — Extended cognitive types

### W2.1 — Prospective memory
- **Holds:** intentions — "when X, do Y" — with the trigger condition IN the record.
- **Storage:** `category = 'instructions'`, fields `trigger_when` (JSON: cron | event-match | threshold), `valid_until`.
- **Write path:** explicit remember; the scheduler/automations plugin registers the trigger.
- **Read path:** **not retrieved by similarity** — surfaced by the *trigger* (event-match via a
  `LIVE SELECT` on the trigger condition, or the cron tick); also listed when the agent asks "what's pending?".
- **Strategy plugin:** `phoenix.cognition.prospective` + scheduler/automations.
- **SurrealDB features:** `LIVE SELECT` on trigger tables; `DEFINE INDEX` on trigger keys.
- **Gate:** "remind me when the deploy finishes" fires exactly once at the event, then marks done.

### W2.2 — Metamemory + trace layer
- **Holds:** memory-about-memory — what was recalled, when, with what rank, for which query.
- **Storage:** `RELATE session:->recalled->memory_record SET at, query, rank, task` — the trace edges.
- **Write path:** the hybrid recall path writes a trace per hit (batched per query).
- **Read path:** `reinforcement(record)` = recent trace count (feeds ranking + decay);
  "what have I been thinking about?" = trace aggregation.
- **Strategy plugin:** `phoenix.cognition.metamemory` + `epistemic` beliefs read traces.
- **SurrealDB features:** graph edges + `GROUP BY` aggregations over traces.
- **Gate:** reinforcement count changes ranking order in a test; epistemic beliefs read real trace counts.

### W2.3 — Affective / salience memory
- **Holds:** importance/valence weighting — what deserves attention and retention priority.
- **Storage:** salience as a scored field on records (`salience f32` updated by events: errors↑, praise↑, age↓).
- **Write path:** salience updates on notable events (failures, operator emphasis, repetition).
- **Read path:** recall weight preset `{salience: high}`; the forgetter keeps high-salience rows past their half-life.
- **Strategy plugin:** `phoenix.cognition.affect`.
- **SurrealDB features:** indexed salience field; decay jobs read it.
- **Gate:** an error-marked memory outlives an equally old neutral one in the decay test.

### W2.4 — Social memory / theory-of-mind
- **Holds:** per-person models — preferences, trust, who-knows-what, interaction history.
- **Storage:** `person` records + `RELATE person:->knows->memory_record` +
  `RELATE person:->trusts->person SET level`; per-person recall = traces filtered by that person.
- **Write path:** attribution at capture (who said it); profile updates on observed preferences.
- **Read path:** "what does Alice prefer?" = `about = 'alice'` scoped recall.
- **Strategy plugin:** `phoenix.cognition.theory_of_mind` + `profile`.
- **SurrealDB features:** graph edges, per-person indexes.
- **Gate:** two people stating conflicting preferences produce two per-person facts, no conflict record.

### W2.5 — Sensory buffer (multimodal raw input)
- **Holds:** high-fidelity pre-compression input (screenshots, audio, large tool outputs).
- **Storage:** SurrealDB **file storage Buckets** for the blobs + `memory_record` metadata rows
  (`category = 'episodic'`, `source_ref = bucket://…`); short `valid_until` (buffer semantics).
- **Write path:** multimodal tool outputs; compression job distills to text + keeps the bucket ref.
- **Read path:** by reference; the distillate is what recall surfaces.
- **Strategy plugin:** `phoenix.cognition.capture` + multimodal tools.
- **SurrealDB features:** **file storage Buckets** (3.x), access-controlled.
- **Gate:** a screenshot lands in a Bucket with a metadata record; the distillate recalls, the blob serves on demand.

---

## Wave 3 — Structural types (how the substrate is indexed and linked)

### W3.1 — Entity knowledge graph (GraphRAG)
- **Storage:** `entity` records + `RELATE entity:->relates->entity SET kind, at, confidence` +
  `RELATE memory_record:->mentions->entity`; entities carry names/aliases (HNSW on descriptions).
- **Write path:** the graph-engine ingestion writes entities/edges; episodes mention entities.
- **Read path:** recall's graph-context subquery; blast-radius queries (`->affects->tests`);
  "what relates to Project Atlas" = one traversal.
- **Strategy plugin:** `phoenix.graph-engine` + `memory.cognition.graph/communities`.
- **SurrealDB features:** `RELATE`, traversal, communities via grouped traversals.
- **Gate:** "what does Project Atlas relate to" = single traversal query mixing graph + vector scores.

### W3.2 — Temporal knowledge graph (bi-temporal)
- **Storage:** edges + entity facts carry `asserted_at` + `valid_from/valid_until` (the substrate's
  tri-temporal fields, applied to graph edges too).
- **Write path:** supersession chains on edges (price changed, role changed) — old edge gets
  `valid_until`, new edge takes over; history stays queryable.
- **Read path:** "what was true when the incident happened" = edges valid AT that timestamp.
- **Strategy plugin:** `graph-engine` temporal updates + `epistemic`.
- **SurrealDB features:** edge fields + time-window WHERE clauses (Zep/Graphiti parity).
- **Gate:** a fact changed last month → query "as of last month" returns the old value.

### W3.3 — Hybrid index (vector + BM25 + graph in one query)
- **Status:** implemented (U2 `recall.rs`) — needs the **sign verification** on v4 cosine
  semantics (similarity [-1,1] vs distance [0,2]) and re-pointing at the substrate.
- **Gate:** one round-trip recall beats the multi-plugin merge in a benchmark test.

### W3.4 — Hierarchical summaries
- **Storage:** `category = 'summary'`, `level` field (turn-set / session / week / project), each
  summarizing the level below, `covers` time-range field.
- **Write path:** the consolidator/summarizer job on schedule + at session close.
- **Read path:** "what happened this week" = level query; agent context assembly pulls the level
  matching the task horizon.
- **Strategy plugin:** `memory.cognition.hierarchy` + `summarize` + `compression`.
- **SurrealDB features:** range queries on `covers`, per-level indexes.
- **Gate:** three levels exist for a busy week; the top level is ≤ the summary budget.

### W3.5 — Case-based memory
- **Storage:** `category = 'case'`: problem embedding + solution reference + outcome +
  `success_count`; reuse ring records (phoenix-decisions) become writers.
- **Write path:** ticket/retrospective close writes a case; decision-reuse hits update stats.
- **Read path:** "have I seen this before?" = KNN on the problem embedding; the top case's
  solution rides the response.
- **Strategy plugin:** retrospectives + `phoenix-decisions` + `memory.cognition.tools`.
- **Gate:** a repeat incident retrieves the previous resolution as the top hit.

### W3.6 — Blackboard
- **Storage:** a `blackboard` table (key/section + entries with `at`/`by`), LIVE SELECT
  subscriptions for every agent in a swarm.
- **Write path:** multi-agent coordination writes sections (plans, findings, claims).
- **Read path:** `LIVE SELECT` pushes entries to all subscribed agents instantly.
- **Strategy plugin:** `memory.cognition.blackboard` + swarm.
- **SurrealDB features:** LIVE SELECT push (already proven embedded in U3).
- **Gate:** agent A's write reaches agent B's subscription in <1s.

### W3.7 — Semantic kernels
- **Storage:** `linked_to` edges + `category = 'knowledge'` atomic records (the zettelkasten view).
- **Strategy plugin:** `phoenix.cognition.zettelkasten`.
- **Gate:** atomic notes link by explicit `linked_to` edges, retrievable by association walk.

---

## Wave 4 — Lifecycle mechanisms (what makes memory improve over time)

All six are **jobs over the substrate**, driven by CHANGEFEED (on write) or cron (scheduled):

| Job | Trigger | Action | Gate |
|---|---|---|---|
| **Consolidator** | N new experiential rows about the same `about` | write one `consolidation`-pillar belief; mark sources as derived-from | 3 observations → 1 belief (test) |
| **Elaborator** | each new record | background `linked_to` edges to entities/authoritative docs | an episode about "Atlas" links to the Atlas entity |
| **Reflector** | cron / on-demand | synthesize `reflect`-pillar insights from traces | reflection cites real traced queries |
| **Dreamer (sleep-time)** | idle window / daily cron | dedupe, re-level summaries, rebuild indexes, run decay | duplicates drop, levels rebuilt (test) |
| **Forgetter** | daily cron | `state = 'forgotten'` past half-life without reinforcement; salience extends half-life | un-recalled row forgotten, reinforced row survives |
| **Reconciler / Calibrator** | each write | conflict → uncertainty record; below-floor confidence → refused to uncertainty | conflict test + below-floor test |

**Reinforcement** = the trace layer's recent-recall count — the single signal that decays
and ranks coherently.

---

## Wave 5 — Surfaces (how agents and humans touch memory)

1. **Agent tools (in-process):** `memory_remember / recall / context / reflect / forget /
   upload / inspect` (M5 spec — seven tools, PhoenixTool pattern, in `phoenix-memory`).
2. **MCP server surface:** the same seven as MCP tools — external agents and any
   MCP-speaking model share Phoenix's memory (also the clean rig-surrealdb replacement).
3. **Panel:** a Memory tab over `LIVE SELECT` — browse by pillar/category, inspect
   provenance, watch traces land in real time.
4. **Hybrid recall API:** the single-query entry point every surface uses
   (`storage::recall` → parameter presets per strategy).

---

## 7. Milestones & effort

| Milestone | Content | Effort | Exit gate |
|---|---|---|---|
| **M1** | Substrate: memory_record fields/edges/PERMISSIONS + adapters from memory.core/journal | 1 agent, ~1 session | new writes land in substrate; old reads work |
| **M2** | Hybrid recall aligned + v4 cosine sign settled + weight presets (W1 read paths) | 1 agent | benchmark: one-query beats multi-plugin merge |
| **M3** | Trust pillars: reconciliation, calibration, collective, trace edges (W4 writers) | 1 agent | conflict→uncertainty test; below-floor refusal test; corroboration test |
| **M4** | Lifecycle jobs: consolidator/elaborator/reflector/dreamer/forgetter (W4 table) | 1-2 agents | the four job gates above |
| **M5** | Per-type strategies: prospective triggers, social graph, affect salience, sensory Buckets, cases, blackboard (W2/W3 remainder) | 1-2 agents | per-type gates above |
| **M6** | Surfaces: seven tools + MCP + panel Memory tab | 1 agent | external MCP client remembers/recalls; panel live |

**Order matters:** M1 → M2 are prerequisites; M3/M4 can run parallel; M5/M6 last.
Each milestone ships behind its tests; the existing 25+ plugins keep compiling throughout
(they're re-pointed, never deleted).

---

## 8. Risks

- **v4 cosine semantics** — settle similarity-vs-distance in M2 before blending (flagged open item)
- **Schema sprawl regression** — arch-test: only the storage crate + declared adapters write `memory_record`
- **Embedded PERMISSIONS** — verify `$auth` binding works on SurrealKV embedded in M1; if not, keep app-side scoping and add DB permissions at server-mode only
- **Recall latency** — the one-query must stay ≤ ~50 ms at Phoenix's data scale; benchmark in M2
- **Plugin behavioral drift** — cognition plugins re-pointed via presets; their old tests become preset-configuration tests
