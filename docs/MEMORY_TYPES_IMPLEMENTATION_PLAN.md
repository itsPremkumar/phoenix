# Phoenix — Full Agentic Memory Implementation Plan (per memory type)

> **Current roadmap:** See [AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md](AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md) for the complete taxonomy, checkout gap assessment, SurrealDB 4 alignment, staged delivery order, and acceptance gates. This document is an earlier detailed design draft; its schema/query sketches must be checked against the current `memory_item` implementation and pinned SurrealDB 4 engine before use.

**Goal:** Implement **every important agentic memory type** in Phoenix on the SurrealDB 4 substrate — concretely, type by type: storage shape, write path, read path, the existing Phoenix plugin that becomes its strategy, the SurrealDB features used, failure modes & edge cases, and the exit gate.

**Foundation (already spec'd in `docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2):** One canonical table `memory_item` (with backward-compatible extension for pillar, category, source_kind/source_ref/source_span, confidence/trust/salience, asserted_at/valid_from/valid_until, supersedes, about, state, owner/workspace/project, embedding HNSW + BM25 FTS) + `RELATE` edges (`linked_to`, `recalled` trace edges, `uncertain_about`, `corroborated_by`) + owner-scoped isolation. Everything below builds on it.

> **Implementation Note (Canonical Schema Decision).** The implementation maintains exactly one canonical record — the pre-existing `memory_item` table, extended in place via `SUBSTRATE_SCHEMA` — ensuring that the "no parallel schemas" rule holds and every pre-substrate read continues to work. The substrate fields (`pillar`, `category`, `trust`, `salience`, `asserted_at`, `valid_until`, `supersedes`, `about`, `source_span`, `trigger_when`, `steps`, `level`, `covers`, `predicate`, `object`, `tags`, `summary`, inline 384-dim `embedding` with HNSW) are added idempotently (`IF NOT EXISTS`). The lifecycle state enum is widened with `uncertain`, `forgotten`, and `superseded`. Edges live in `linked_to`, `recalled`, `uncertain_about`, and `corroborated_by` relation tables. Owner scoping (`owner_id`) is strictly enforced in the storage crate on every query. The durable write API is `phoenix_storage_surrealdb::memory_substrate::MemorySubstrate`; lifecycle background jobs access it via `phoenix-memory::lifecycle_jobs::bridge`.

**Design Rule:** The substrate is the sole owner of durable memory rows. Existing plugins (`memory.cognition.*`, `phoenix-memory`, `phoenix-graph-engine`, `phoenix-swarm`, etc.) become **strategies** — parameter presets, specialized writers, and background maintenance jobs over the substrate. No parallel schemas.

---

## Architecture Overview & Substrate Matrix

```
┌────────────────────────────────────────────────────────────────────────────────────────┐
│                                 SURFACES & INTERFACES                                  │
│  In-Process Tools (7)  │   MCP Server (rmcp)   │   Reactive TUI / Web Panel (LIVE SELECT)│
└───────────────────────────────────────────┬────────────────────────────────────────────┘
                                            │
┌───────────────────────────────────────────▼────────────────────────────────────────────┐
│                             STRATEGY & CONGNITION LAYER                                │
│    Working (W1.1)    │    Episodic (W1.2)   │    Semantic (W1.3)   │  Procedural (W1.4)│
│    Prospective (W2.1)│    Metamemory (W2.2) │    Affective (W2.3)  │  Social (W2.4)    │
│    Sensory (W2.5)    │    Goal/Plan (W2.6)  │    Negative (W2.7)   │  GraphRAG (W3.1)  │
│    Temporal KG (W3.2)│    HippoRAG (W3.3)   │    Zettelkasten(W3.4)│  Hierarchy (W3.5) │
│    Case-Based (W3.6) │    Spatial (W3.7)    │    Blackboard (W3.8) │  Epistemic (W4)   │
└───────────────────────────────────────────┬────────────────────────────────────────────┘
                                            │
┌───────────────────────────────────────────▼────────────────────────────────────────────┐
│                          AUTONOMOUS LIFECYCLE MECHANISMS                               │
│  Consolidator  │  Elaborator  │  Reflector  │  Dreamer  │  Forgetter  │  Reconciler    │
│  (Clustering)  │ (Link Graph) │(Trace Synth)│ (Dedupe)  │ (Decay/TTL) │(Conflict Gate) │
└───────────────────────────────────────────┬────────────────────────────────────────────┘
                                            │
┌───────────────────────────────────────────▼────────────────────────────────────────────┐
│                        CANONICAL SURREALDB 4 SUBSTRATE                                 │
│   Table: memory_item (Tri-temporal, Pillar, Category, Trust, Salience, 384d HNSW, BM25)│
│   Edges: linked_to  │  recalled (Traces)  │  uncertain_about  │  corroborated_by       │
│   Aux:   memory_blackboard (LIVE SELECT)  │  SurrealDB File Buckets (Sensory Blobs)    │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

---

## Wave 1 — The Four Core Foundational Pillars

### W1.1 — Working Memory
- **Taxonomy & Cognitive Role:** Short-term active scratchpad, current task context, open execution thread, active tool call state, and recent in-flight plans.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'context'`, `pillar = 'experiential'`, `state = 'active'`, `valid_until = time::now() + session_duration` (short TTL), `about = thread_id` or `session_id`, `source_kind = 'turn'`.
  - Content: JSON or markdown structure carrying `{ thread_id, active_step, scratchpad, variables, tool_buffer }`.
- **Write Path:**
  - Triggered at every agent turn boundary (pre-execution state update and post-tool return).
  - Each write creates a new `memory_item` record.
  - Automatically supersedes the prior turn's working memory record via tri-temporal chaining: previous record receives `valid_until = time::now()`, `state = 'superseded'`, while the new record sets `supersedes = prev_record_id`.
- **Read Path:**
  - Query: Hybrid preset with vector disabled, ordered by recency.
    ```surql
    SELECT * FROM memory_item
    WHERE owner_id = $owner AND category = 'context' AND about = $thread_id AND state = 'active'
      AND (valid_until IS NONE OR valid_until > time::now())
    ORDER BY created_at DESC LIMIT 1;
    ```
- **Strategy Plugin:** `phoenix.cognition.working` + `phoenix-memory::core::context`.
- **SurrealDB Features Used:** Tri-temporal supersession (`supersedes`), datetime comparisons on `valid_until`, composite index on `[owner_id, category, about, state]`.
- **Failure Modes & Edge Cases:** Abandoned sessions leave dangling active records. Handled by TTL expiration (`valid_until < time::now()`) and daily Forgetter sweep.
- **Exit Gate & Test:** Test `working_memory_turn_supersession`: A new turn writes a rolling context record; the previous record is marked `superseded`; context read returns exclusively the latest record; expired context drops automatically.

---

### W1.2 — Episodic Memory
- **Holds:** Verbatim autobiographical experiences — user prompts, agent turns, tool calls, execution payloads, and timestamped session events with strict provenance.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'episodic'`, `pillar = 'experiential'`, `source_kind = 'turn' | 'tool_call' | 'event'`, `source_ref = message_id | run_id`, `source_span = verbatim_text_slice`, `asserted_at = event_timestamp`, `state = 'active'`, `trust = 0.8`, `confidence = 1.0` (direct observation).
  - Graph Edges: `session -> recalled -> memory_item` when retrieved; `memory_item -> linked_to -> memory_item` when a turn follows a preceding turn.
- **Write Path:**
  - Ingested via changefeed or event adapter from `phoenix-journal` and agent transcript streaming.
  - **Write-once, immutable:** Episodic records are never updated in place. If an experience is re-evaluated, an elaboration or reflection record is written and linked via `linked_to` (`kind = 'derives_from'`).
- **Read Path:**
  - Time-windowed lexical + vector queries. Preserves exact linguistic spans for anaphora resolution.
    ```surql
    SELECT id, content, source_ref, source_span, asserted_at,
           vector::similarity::cosine(embedding, $qvec) AS semantic,
           search::score(1) AS lexical
    FROM memory_item WITH HNSW, INDEX memory_fts
    WHERE owner_id = $owner AND category = 'episodic' AND state = 'active'
      AND asserted_at >= $start_time AND asserted_at <= $end_time
      AND (content @@ $qtext OR embedding <|128,256|> $qvec)
    ORDER BY (semantic * 0.6 + lexical * 0.4) DESC LIMIT 10;
    ```
- **Strategy Plugin:** `phoenix.cognition.capture` + `phoenix-journal` writers.
- **SurrealDB Features Used:** Datetime range filtering on `asserted_at`, BM25 full-text analyzer (`search::score`), HNSW cosine similarity.
- **Failure Modes & Edge Cases:** High-frequency event flooding. Mitigated by write batching, deduplication against identical `source_ref`, and background compression by hierarchical summaries.
- **Exit Gate & Test:** Test `episodic_retrieval_provenance`: Querying "what happened on Tuesday" retrieves verbatim conversational turn spans with exact `source_ref` thread links and timestamps.

---

### W1.3 — Semantic Memory
- **Holds:** Distilled, declarative facts about the world, codebase, domain, and user (e.g., "Postgres runs on port 5432", "User prefers TypeScript over JavaScript").
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'knowledge'`, `pillar = 'authoritative'` (from uploaded docs/system prompts) or `pillar = 'experiential'` (inferred from dialog), `about = subject_entity_key`, `predicate = relation_verb`, `object = value_or_target`, `confidence = 0.6..1.0`, `trust = 0.5..1.0`, `state = 'active'`.
  - Graph Edges: `memory_item -> linked_to -> memory_item` (`kind = 'supports' | 'contradicts'`).
- **Write Path:**
  - Explicit user memory instructions (`remember`), document ingestion (`upload`), or distillation by the Consolidator job.
  - Pre-write reconciliation check: Look up existing active records matching `about` and `predicate`.
    - If new assertion contradicts existing: If same trust stream, supersede old record. If conflicting between `authoritative` and `experiential`, create an `uncertainty` record linking both without silent overwrite.
- **Read Path:**
  - Hybrid search balanced between BM25 text, HNSW vector, and entity `about` index lookup.
- **Strategy Plugin:** `phoenix-memory::core` typed-record adapter + `grounding` and `preferences` writers.
- **SurrealDB Features Used:** BM25 analyzer, HNSW 384-dim index, `about` index, tri-temporal validity checks (`valid_from <= now AND (valid_until IS NONE OR valid_until > now)`).
- **Failure Modes & Edge Cases:** Subtle contradiction (e.g., "favorite color is blue" vs "favorite color is navy"). Handled by entity-attribute matching and reconciliation routing.
- **Exit Gate & Test:** Test `semantic_reconciliation_conflict`: Writing a conflicting preference creates an uncertainty record linked via `uncertain_about` rather than silently clobbering the authoritative record.

---

### W1.4 — Procedural Memory
- **Holds:** Validated how-to execution knowledge — skills, multi-step tool recipes, playbooks, execution constraints, and empirical success/failure statistics.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'procedural'`, `pillar = 'experiential'`, `about = task_type`, `steps = [ { step: 1, tool: "git", action: "status" }, ... ]`, `success_count = i64`, `fail_count = i64`, `confidence = success / (success + fail + epsilon)`, `last_used = datetime`.
- **Write Path:**
  - Promoted by `phoenix-skill-evolution` or recorded on execution workflow completion.
  - After execution of a procedure:
    ```surql
    UPDATE memory_item SET
      success_count += 1,
      last_used = time::now(),
      confidence = (success_count + 1) / (success_count + fail_count + 1)
    WHERE record_id = $proc_id AND owner_id = $owner;
    ```
- **Read Path:**
  - Retrieved by task embedding or skill name match. Filtered by confidence threshold:
    ```surql
    SELECT *, vector::similarity::cosine(embedding, $task_vec) AS task_sim
    FROM memory_item WITH HNSW
    WHERE owner_id = $owner AND category = 'procedural' AND state = 'active'
      AND confidence >= 0.4
    ORDER BY (task_sim * 0.7 + confidence * 0.3) DESC LIMIT 3;
    ```
- **Strategy Plugin:** `phoenix.cognition.skills` + `phoenix-skill-evolution` + `phoenix-skills`.
- **SurrealDB Features Used:** Atomic arithmetic updates (`SET success_count += 1`), JSON array field `steps`, HNSW index on task description.
- **Failure Modes & Edge Cases:** Procedural degradation (e.g., external tool API broke). Mitigated by confidence drops on failure: consecutive failures drop the item below retrieval floor (`CALIBRATION_FLOOR`).
- **Exit Gate & Test:** Test `procedural_outcomes_accumulate`: Consecutive failures reduce confidence below 0.35, dropping it from active task recommendations until repaired.

---

## Wave 2 — Extended Cognitive & Behavioral Memory Types

### W2.1 — Prospective Memory (Intentions & Deferred Triggers)
- **Taxonomy & Cognitive Role:** Future-oriented intentions, delayed actions, reminders, and condition-action bindings ("When deployment finishes, run e2e tests", "Remind me at 9am").
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'instructions'`, `pillar = 'authoritative'`, `trigger_when = { kind: 'cron'|'event'|'state', spec: '...', fired: false }`, `valid_until = deadline`, `state = 'active'`.
- **Write Path:**
  - Created via `memory_remember` or scheduler plugins with explicit trigger payloads.
  - Registered into SurrealDB `LIVE SELECT` streams or runtime scheduler tables.
- **Read Path:**
  - Polled or pushed via `LIVE SELECT` on event conditions or datetime window:
    ```surql
    SELECT * FROM memory_item
    WHERE owner_id = $owner AND category = 'instructions' AND state = 'active'
      AND trigger_when.kind = 'cron'
      AND trigger_when.fire_at <= time::now();
    ```
- **Strategy Plugin:** `phoenix.cognition.prospective` + `phoenix-scheduler`.
- **SurrealDB Features Used:** `LIVE SELECT`, JSON index on `trigger_when.kind`, datetime filtering.
- **Failure Modes & Edge Cases:** Missed triggers due to node restart. Mitigated by catch-up sweeps during system startup (`due_intentions` query).
- **Exit Gate & Test:** Test `due_intentions_fire_and_archive`: Stored intention fires upon reaching trigger condition, invokes handler, and updates `state = 'superseded'` (or `archived`) with `trigger_when.fired = true`.

---

### W2.2 — Metamemory & The Trace Layer
- **Taxonomy & Cognitive Role:** Memory-about-memory: introspective awareness of recall frequency, confidence calibration, retrieval utility, and query histories.
- **Storage Shape:**
  - Relation Table: `recalled` (`session -> recalled -> memory_item`)
  - Fields: `at = datetime`, `query = string`, `rank = u32`, `task = string`, `owner_id = string`.
- **Write Path:**
  - Every execution of `recall_hybrid` writes batched `recalled` edges for each record in the top-K result set.
- **Read Path:**
  - Graph counting aggregation determining recent reinforcement:
    ```surql
    SELECT COUNT() FROM $parent.id<-recalled<-session
    WHERE at > time::now() - 30d GROUP ALL;
    ```
- **Strategy Plugin:** `phoenix.cognition.metamemory` + `phoenix-memory::lifecycle_jobs::reflector`.
- **SurrealDB Features Used:** `RELATE` edge statements, reverse graph traversals (`<-recalled<-session`), time-windowed count aggregations.
- **Failure Modes & Edge Cases:** Trace table explosion. Mitigated by periodic trace aggregation into summary counters on `memory_item` (`recall_count`) and age-based trace pruning.
- **Exit Gate & Test:** Test `trace_recall_feeds_reinforcement`: Successive recalls increment the trace count; records with higher recall reinforcement rank higher in subsequent queries.

---

### W2.3 — Affective & Salience Memory
- **Taxonomy & Cognitive Role:** Emotional tone, urgency, criticality, and user emphasis weighting. Dictates attention allocation and decay resistance.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `salience = f64` (0.0 to 1.0), `importance = f64`, `tags = [ 'security', 'critical', 'praise', 'error' ]`.
- **Write Path:**
  - Updated upon high-stakes events (security alerts, tool failures, explicit user emphasis, praise/correction).
  - Explicit salience boost:
    ```surql
    UPDATE memory_item SET salience = math::min([1.0, salience + 0.3])
    WHERE record_id = $id AND owner_id = $owner;
    ```
- **Read Path:**
  - Recall queries scale ranking and decay half-life by `salience`.
- **Strategy Plugin:** `phoenix.cognition.affect`.
- **SurrealDB Features Used:** Mathematical helper functions (`math::min`), numeric index on `salience`.
- **Failure Modes & Edge Cases:** Runaway salience inflation. Mitigated by global normalization bounds `[0.0, 1.0]` and decay scaling.
- **Exit Gate & Test:** Test `affect_salience_decay_damping`: High-salience records resist Ebbinghaus decay cycles, surviving long after low-salience records of identical age are forgotten.

---

### W2.4 — Social Memory & Theory of Mind
- **Taxonomy & Cognitive Role:** Individual user models, persona profiles, communication preferences, trust ratings, and collaborative role allocations.
- **Storage Shape:**
  - Table: `memory_item` (with `category = 'identity'`, `about = user_or_agent_id`)
  - Edges: `RELATE person:->knows->memory_item`, `RELATE person:->trusts->person SET level = 0.85`.
- **Write Path:**
  - Extracted from interaction patterns, explicit preferences, or user onboarding dialogs.
- **Read Path:**
  - Scoped graph queries retrieving user profile and preferences when a session opens:
    ```surql
    SELECT content, tags, confidence FROM memory_item
    WHERE owner_id = $owner AND category = 'identity' AND about = $user_id AND state = 'active';
    ```
- **Strategy Plugin:** `phoenix.cognition.theory_of_mind` + `phoenix-memory::core::profile`.
- **SurrealDB Features Used:** Relational edges, `about` lookup indexes.
- **Failure Modes & Edge Cases:** Contradictory statements across different users. Resolved by keeping per-user namespaces (`about = user_id`) rather than treating them as global facts.
- **Exit Gate & Test:** Test `social_theory_of_mind_isolation`: Preferences asserted by User A and User B are stored independently without triggering conflict reconciliation.

---

### W2.5 — Sensory Buffer & Multimodal Ingestion
- **Taxonomy & Cognitive Role:** High-volume, raw sensory feeds (screenshots, audio buffers, binary tool dumps, browser DOM trees) preceding distillation.
- **Storage Shape:**
  - Storage: SurrealDB File Storage Buckets (`bucket://sensory/...`) for binary assets.
  - Table: `memory_item` for metadata: `category = 'episodic'`, `source_kind = 'multimodal_buffer'`, `source_ref = 'bucket://sensory/screen_123.png'`, `valid_until = time::now() + 2h` (ephemeral buffer).
- **Write Path:**
  - Large payload saved directly to bucket; metadata record written to `memory_item`.
  - Background vision/audio summarizer distills key text/facts into semantic records referencing the source blob.
- **Read Path:**
  - Text queries retrieve the distilled metadata; binary payload fetched on-demand by URI.
- **Strategy Plugin:** `phoenix.cognition.capture` + `phoenix-tools::multimodal`.
- **SurrealDB Features Used:** SurrealDB File Buckets, short `valid_until` TTL.
- **Failure Modes & Edge Cases:** Storage exhaustion from raw images/audio. Mitigated by automatic bucket cleanup jobs targeting expired `memory_item` records.
- **Exit Gate & Test:** Test `sensory_bucket_ingestion_and_distillation`: Raw multimodal blob stores in bucket, creates short-TTL metadata record, and triggers distillation before blob pruning.

---

### W2.6 — Goal & Task-Plan Memory
- **Taxonomy & Cognitive Role:** Hierarchical representation of active objectives, subtasks, task status trees, dependencies, and execution blockers.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'instructions'`, `about = goal_id`, `predicate = 'parent_goal'`, `object = parent_id`, `steps = [ { task_id: "t1", status: "completed" }, { task_id: "t2", status: "in_progress" } ]`, `state = 'active'`.
  - Edges: `memory_item:subtask -> linked_to -> memory_item:goal` (`kind = 'derives_from'`).
- **Write Path:**
  - Updated by planner agents during goal breakdown, execution status transitions, and task completion.
- **Read Path:**
  - Hierarchical tree reconstruction query retrieving active plan state.
- **Strategy Plugin:** `phoenix-agent::planner` + `phoenix-superagent::memory`.
- **SurrealDB Features Used:** Graph edge traversals (`->linked_to->`), JSON array operations on `steps`.
- **Failure Modes & Edge Cases:** Orphaned subtasks if parent goal aborts. Handled by cascading status updates: aborting a parent goal propagates `state = 'superseded'` to children.
- **Exit Gate & Test:** Test `goal_plan_hierarchy_state`: Task completion updates subtask steps in place and propagates completion status to the parent goal.

---

### W2.7 — Negative Memory & Anti-Patterns
- **Taxonomy & Cognitive Role:** Explicit memory of failures, prohibited actions, security violations, and known anti-patterns ("Do not run rm -rf on /var", "Never invoke tool X with arg Y").
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'instructions'`, `pillar = 'authoritative'`, `tags = [ 'anti_pattern', 'safety', 'negative' ]`, `confidence = 1.0`, `salience = 1.0`, `state = 'active'`.
- **Write Path:**
  - Written after safety violations, post-incident retrospectives, or manual operator veto.
- **Read Path:**
  - Queried during pre-execution safety screening prior to tool dispatch:
    ```surql
    SELECT * FROM memory_item
    WHERE owner_id = $owner AND category = 'instructions'
      AND tags CONTAINS 'anti_pattern' AND state = 'active'
      AND vector::similarity::cosine(embedding, $action_vec) > 0.85;
    ```
- **Strategy Plugin:** `phoenix-memory::negative` + `phoenix-exec::safety_policy`.
- **SurrealDB Features Used:** Vector similarity screening, tag containment indexes (`CONTAINS`).
- **Failure Modes & Edge Cases:** Over-generalized prohibitions blocking legitimate actions. Mitigated by explicit `source_span` context matching.
- **Exit Gate & Test:** Test `negative_memory_safety_block`: High-similarity match with an anti-pattern record flags planned action and halts tool execution.

---

## Wave 3 — Structural, Associative & Relational Memory Types

### W3.1 — Entity Knowledge Graph (GraphRAG)
- **Taxonomy & Cognitive Role:** Structured domain ontology representing named entities (people, repositories, functions, concepts) and typed relationships.
- **Storage Shape:**
  - Table: `memory_item` for entities (`category = 'identity' | 'knowledge'`, `about = entity_id`).
  - Edges: `linked_to` (`kind = 'relates' | 'depends_on' | 'defines' | 'calls'`), plus pre-existing `memory_rel`.
- **Write Path:**
  - Automated extraction via `phoenix-graph-engine` on ingested documents, code commits, and transcripts.
- **Read Path:**
  - Multi-hop graph traversal combining vector seed discovery with 2-hop radius expansion.
    ```surql
    SELECT id, content,
           ->linked_to->memory_item AS out_relations,
           <-linked_to<-memory_item AS in_relations
    FROM memory_item
    WHERE record_id = $entity_id AND owner_id = $owner;
    ```
- **Strategy Plugin:** `phoenix.graph-engine` + `phoenix-memory::cognition::graph`.
- **SurrealDB Features Used:** Bidirectional graph traversals (`->linked_to->`, `<-linked_to<-`), recursive depth limits.
- **Failure Modes & Edge Cases:** Graph density explosion (hub nodes with 10k edges). Mitigated by `GRAPH_SCORE_SATURATION = 3` and limit caps on edge expansions.
- **Exit Gate & Test:** Test `graphrag_entity_traversal`: Entity query expands neighbours up to 2 hops, returning both lexical definitions and connected nodes in a single response payload.

---

### W3.2 — Temporal Knowledge Graph (Bi-Temporal)
- **Taxonomy & Cognitive Role:** Historical truth modeling: distinguishes assertion time (`asserted_at`) from world validity period (`valid_from` to `valid_until`).
- **Storage Shape:**
  - Fields: `asserted_at = datetime`, `valid_from = datetime`, `valid_until = option<datetime>`, `supersedes = option<string>`, `predicate = string`, `object = string`.
- **Write Path:**
  - When an entity's attribute changes:
    1. Close current record: `UPDATE memory_item SET valid_until = time::now(), state = 'superseded' WHERE ...`
    2. Insert new record: `valid_from = time::now()`, `valid_until = NONE`, `supersedes = old_id`.
- **Read Path:**
  - Point-in-time "as-of" queries:
    ```surql
    SELECT * FROM memory_item
    WHERE owner_id = $owner AND about = $entity AND predicate = $field
      AND valid_from <= $as_of_time
      AND (valid_until IS NONE OR valid_until > $as_of_time);
    ```
- **Strategy Plugin:** `phoenix-graph-engine::temporal` + `phoenix-memory::epistemic`.
- **SurrealDB Features Used:** Datetime inequality operators (`<=`, `>`), tri-temporal index `[owner_id, about, valid_from, valid_until]`.
- **Failure Modes & Edge Cases:** Retroactive backdated assertions. Handled by distinguishing `asserted_at` (now) from `valid_from` (past timestamp).
- **Exit Gate & Test:** Test `temporal_kg_point_in_time_query`: A role changed last week; query "as of last month" returns former value, while query "as of today" returns current value.

---

### W3.3 — Hippocampal Associative Memory (HippoRAG)
- **Taxonomy & Cognitive Role:** Associative memory imitating hippocampal indexing: performs spreading activation across semantic nodes to surface non-obvious multi-hop connections.
- **Storage Shape:**
  - Nodes: `memory_item`
  - Edges: `linked_to` with edge weight `confidence` representing synaptic strength.
- **Write Path:**
  - Elaborator background job computes association strengths between co-occurring entities and writes `linked_to` edges.
- **Read Path:**
  - Seed nodes identified via vector KNN, followed by spreading activation traversal across `linked_to` edges.
- **Strategy Plugin:** `phoenix.cognition.hippo` + `phoenix-memory::cognition_engine`.
- **SurrealDB Features Used:** HNSW seed selection, graph edge weights, bounded breadth-first traversal.
- **Failure Modes & Edge Cases:** Spreading activation runaway over unrelated clusters. Prevented by decay damping factor (0.85 per hop) and maximum depth = 2.
- **Exit Gate & Test:** Test `hipporag_associative_walk`: Query for Node A surfaces non-lexically matching Node C via intermediate bridge Node B across `linked_to` edges.

---

### W3.4 — Semantic Kernels & Zettelkasten
- **Taxonomy & Cognitive Role:** Dense network of atomic, self-contained thought units linked by explicit epistemological semantics (`elaborates`, `contradicts`, `supports`, `derives_from`).
- **Storage Shape:**
  - Table: `memory_item` (`category = 'knowledge'`, `summary = atomic_title`).
  - Edges: `linked_to` with schema constraint `kind IN ['elaborates', 'contradicts', 'supports', 'derives_from']`.
- **Write Path:**
  - Synthesized by users or Reflector/Consolidator jobs with mandatory association linking to at least one parent note.
- **Read Path:**
  - Association walk queries navigating typed relationships.
- **Strategy Plugin:** `phoenix.cognition.zettelkasten`.
- **SurrealDB Features Used:** `TYPE RELATION`, enum assertion on edge attributes.
- **Failure Modes & Edge Cases:** Orphaned notes. Prevented by validation checks requiring at least one link candidate on insert.
- **Exit Gate & Test:** Test `zettelkasten_association_walk`: Navigating from note X through `supports` edges returns all corroborating evidence nodes.

---

### W3.5 — Hierarchical Summaries
- **Taxonomy & Cognitive Role:** Multi-scale compression pyramid: turns consolidated into session summaries, sessions into daily digests, days into weekly briefs, and briefs into project milestones.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'summary'`, `pillar = 'consolidation'`, `level = 1..5` (1=turn-cluster, 2=session, 3=daily, 4=weekly, 5=project), `covers = '2026-11-01..2026-11-07'`.
  - Edges: `memory_item:summary_lvl2 -> linked_to -> memory_item:summary_lvl1` (`kind = 'derives_from'`).
- **Write Path:**
  - Scheduled background runs of `phoenix-memory::lifecycle_jobs::dreamer` and `summarization` workers.
- **Read Path:**
  - Multi-resolution queries: Retrieves appropriate level based on the agent's current task horizon.
- **Strategy Plugin:** `phoenix.cognition.hierarchy` + `phoenix-memory::summarize`.
- **SurrealDB Features Used:** Level indexing (`level`), range filtering on `covers`.
- **Failure Modes & Edge Cases:** Stale summaries following new turn writes. Addressed by invalidation flags and Dreamer re-summarization triggers.
- **Exit Gate & Test:** Test `hierarchical_summary_pyramid`: A week of conversation activity produces Level 1, 2, and 3 summaries with explicit `covers` time ranges and derivation links.

---

### W3.6 — Case-Based Reasoning Memory
- **Taxonomy & Cognitive Role:** Stores past problem-solution-outcome episodes to enable analogical reuse ("I solved a similar CMake linker error last month by adding flag -fPIC").
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'case'`, `pillar = 'experiential'`, `about = problem_domain`, `summary = problem_statement`, `steps = solution_actions`, `success_count = i64`, `embedding = problem_vector`.
- **Write Path:**
  - Generated when a problem ticket, bug fix, or complex incident is marked resolved.
- **Read Path:**
  - Problem vector KNN search retrieving past matching cases:
    ```surql
    SELECT id, summary, steps, success_count,
           vector::similarity::cosine(embedding, $problem_vec) AS problem_sim
    FROM memory_item WITH HNSW
    WHERE owner_id = $owner AND category = 'case' AND state = 'active'
    ORDER BY problem_sim DESC LIMIT 3;
    ```
- **Strategy Plugin:** `phoenix-decisions` reuse ring + `phoenix-memory::case`.
- **SurrealDB Features Used:** HNSW indexing on problem vectors, structured JSON `steps`.
- **Failure Modes & Edge Cases:** Applying solutions across incompatible runtime environments. Mitigated by context tags (`tags = ['linux', 'rust_1.82']`).
- **Exit Gate & Test:** Test `case_based_analogical_retrieval`: Embedding a compiler error returns the historical case containing the exact patch steps that previously resolved it.

---

### W3.7 — Spatial & Architectural Memory
- **Taxonomy & Cognitive Role:** Mental maps of physical or software environments: repository directory structures, service boundaries, network zones, and workspace topologies.
- **Storage Shape:**
  - Table: `memory_item`
  - Fields: `category = 'knowledge'`, `about = file_or_module_path`, `predicate = 'parent_directory' | 'exports' | 'imports'`, `object = target_path`, `tags = [ 'architecture', 'module' ]`.
- **Write Path:**
  - Ingested by `phoenix-codeintel` / `codegraph` workspace scanners during repo indexing.
- **Read Path:**
  - Path prefix lookups and topological sort queries.
- **Strategy Plugin:** `phoenix-codeintel` + `phoenix-memory::spatial`.
- **SurrealDB Features Used:** Prefix string indexing, graph containment relations.
- **Failure Modes & Edge Cases:** File moves and refactorings causing topology drift. Handled by file-watcher update streams superseding old paths.
- **Exit Gate & Test:** Test `spatial_topology_resolution`: Querying a module path resolves its surrounding architectural dependencies and sibling files.

---

### W3.8 — Shared Swarm Memory & Blackboard
- **Taxonomy & Cognitive Role:** Global multi-agent communication board: partitioned by topic, enabling decentralized coordination, hypothesis sharing, and claims.
- **Storage Shape:**
  - Table: `memory_blackboard`
  - Fields: `owner_id = string`, `swarm_id = string`, `topic = string`, `key = string`, `payload = object`, `written_by = agent_id`, `state = 'active' | 'archived'`.
- **Write Path:**
  - Written via `MemorySubstrate::blackboard_post`:
    ```surql
    UPSERT memory_blackboard:[ $owner, $swarm, $topic, $key ] SET
      owner_id = $owner, swarm_id = $swarm, topic = $topic, key = $key,
      payload = $payload, written_by = $agent_id, updated_at = time::now();
    ```
- **Read Path:**
  - Read via point lookup or streamed in real time to all peer agents via `LIVE SELECT`:
    ```surql
    LIVE SELECT * FROM memory_blackboard
    WHERE owner_id = $owner AND swarm_id = $swarm AND topic = $topic;
    ```
- **Strategy Plugin:** `phoenix-swarm` + `phoenix-memory::blackboard`.
- **SurrealDB Features Used:** Composite primary keys, `LIVE SELECT` push notifications, flexible object payloads.
- **Failure Modes & Edge Cases:** Split-brain writes on the same key. Resolved by SurrealDB's transactional record locks and atomic updates.
- **Exit Gate & Test:** Test `blackboard_roundtrip_and_sections`: Agent A posts a plan payload; Agent B reads or receives via `LIVE SELECT` within <100ms.

---

## Wave 4 — Trust, Belief & Epistemic Verification Types

### W4.1 — Calibrated Memory & Write-Floor Gating
- **Taxonomy & Cognitive Role:** Safeguard against low-confidence hallucinations becoming permanent ground-truth beliefs. Enforces write gating.
- **Storage Shape:**
  - Substrate Threshold: `CALIBRATION_FLOOR = 0.35`.
  - Normal writes: `confidence >= 0.35` -> saved as intended category.
  - Sub-floor writes: `confidence < 0.35` -> forced into `category = 'uncertainty'`, `state = 'uncertain'`.
- **Write Path:**
  - Inside `MemorySubstrate::remember`:
    ```rust
    let (category, state) = if req.confidence < CALIBRATION_FLOOR {
        ("uncertainty".to_string(), "uncertain".to_string())
    } else {
        (req.category.clone(), "active".to_string())
    };
    ```
- **Read Path:**
  - `recall_hybrid` queries explicitly exclude `state = 'uncertain'` and `category = 'uncertainty'` by default.
- **Strategy Plugin:** `phoenix-memory::calibration` + `phoenix-memory::epistemic`.
- **SurrealDB Features Used:** Table `category` assertion check, `state` index filtering.
- **Failure Modes & Edge Cases:** Overly conservative floor suppressing valuable weak hints. Overcome by providing an explicit `include_uncertain` toggle for exploratory agent modes.
- **Exit Gate & Test:** Test `calibration_gate_writes_uncertainty_and_never_overwrites`: Assertion with confidence 0.20 is automatically routed to category `uncertainty` with state `uncertain` and never replaces an existing belief.

---

### W4.2 — Uncertainty & Reconciliation Memory
- **Taxonomy & Cognitive Role:** First-class non-destructive contradiction management (SurrealDB Pillar 3): conflicting facts are preserved as an uncertainty dilemma rather than silently overwritten.
- **Storage Shape:**
  - Table: `memory_item`
  - Record: `category = 'uncertainty'`, `source_kind = 'reconciliation'`, `content = "Contradiction detected: X vs Y"`.
  - Edges: `uncertain_record -> uncertain_about -> assertion_A`, `uncertain_record -> uncertain_about -> assertion_B`.
- **Write Path:**
  - Triggered in `MemorySubstrate::reconcile` when a new assertion clashes with an existing active record for the same `about` subject.
  - If existing is `authoritative` and new is `experiential`: Both records remain active, and an uncertainty record is created linking both.
  - If both are the same stream: New record supersedes old (`valid_until = now`, `state = 'superseded'`).
- **Read Path:**
  - Inspected by introspection tools or surfaced when an agent explicitly asks about ambiguities.
- **Strategy Plugin:** `phoenix-memory::reconciliation` + `phoenix-memory::lifecycle_jobs::reconciler`.
- **SurrealDB Features Used:** `TYPE RELATION` edge `uncertain_about`, multi-record atomic transactions.
- **Failure Modes & Edge Cases:** Churn from repeated contradictory statements. Mitigated by linking subsequent conflicts to existing uncertainty clusters.
- **Exit Gate & Test:** Test `reconcile_authoritative_vs_experiential_writes_an_uncertainty_record`: Clashing statements between uploaded docs and user dialog preserve both assertions and generate an uncertainty edge link.

---

### W4.3 — Collective Corroboration & Multi-Agent Consensus
- **Taxonomy & Cognitive Role:** Multi-agent corroboration tracking: assertions made by multiple independent agents are tracked individually without loss of provenance.
- **Storage Shape:**
  - Table: `memory_item` for the primary assertion.
  - Relation: `corroborated_by` (`primary_item -> corroborated_by -> provenance_item`)
  - Fields on edge: `by_agent = agent_id`, `at = datetime`, `scope = string`.
- **Write Path:**
  - Executed via `MemorySubstrate::corroborate`:
    1. Creates a provenance support record (`kind = 'corroboration'`).
    2. Writes `corroborated_by` relation edge connecting primary memory to provenance support.
    3. Evaluates promotion: If count of distinct agents in `corroborated_by` >= threshold (e.g., 3), flips primary memory pillar from `experiential` to `authoritative`.
- **Read Path:**
  - `corroboration_count` aggregates distinct corroborating agents.
- **Strategy Plugin:** `phoenix-swarm::consensus` + `phoenix-memory::collective`.
- **SurrealDB Features Used:** Relational edge indexing (`corroborated_by_target` index on `[out, by_agent]`), dynamic promotion updates.
- **Failure Modes & Edge Cases:** Sybil attacks by cloned subagents. Prevented by agent identity validation and distinct principal verification.
- **Exit Gate & Test:** Test `corroborate_writes_separate_provenance_and_promotes`: 3 independent agent assertions link via `corroborated_by` and trigger promotion to `authoritative` pillar.

---

### W4.4 — Parametric vs Non-Parametric Memory Alignment
- **Taxonomy & Cognitive Role:** Epistemic grounding between model parametric weights (internal training) and non-parametric substrate facts (retrieved knowledge). Prevents hallucinations.
- **Storage Shape:**
  - Table: `memory_item` (`pillar = 'authoritative'`, `tags = ['grounding_anchor']`).
- **Write Path:**
  - Seeded from verified system documentation, verified tool schemas, and environment variables.
- **Read Path:**
  - Injected as high-priority prefix context blocks during prompt assembly, overriding conflicting model generations.
- **Strategy Plugin:** `phoenix-memory::grounding`.
- **SurrealDB Features Used:** Fast primary key lookups, authoritative pillar filtering.
- **Failure Modes & Edge Cases:** Prompt truncation pushing grounding anchors out of context. Guarded by reserved context budgeting in `phoenix-memory::core::context`.
- **Exit Gate & Test:** Test `parametric_grounding_override`: Substrate assertion takes precedence in prompt assembly over contradictory default prompt assumptions.

---

### W4.5 — Epistemic Beliefs & Fact Revision
- **Taxonomy & Cognitive Role:** Probabilistic truth maintenance: beliefs updated via Bayesian-style confidence adjustments based on ongoing experiential evidence.
- **Storage Shape:**
  - Table: `memory_item` (`confidence = f64`, `trust = f64`, `pillar = 'reflection' | 'consolidation'`).
- **Write Path:**
  - Revised by the Reflector and Elaborator jobs: positive feedback reinforces `confidence = math::min([1.0, confidence + 0.1])`, negative feedback reduces confidence.
- **Read Path:**
  - Ranked by combined calibration score: `confidence * trust * salience`.
- **Strategy Plugin:** `phoenix.cognition.epistemic`.
- **SurrealDB Features Used:** Arithmetic updates, conditional state transitions.
- **Failure Modes & Edge Cases:** Confidence oscillation. Stabilized using exponential moving averages.
- **Exit Gate & Test:** Test `epistemic_belief_revision`: Repeated confirming tool observations incrementally boost record confidence toward 1.0.

---

## Wave 5 — Autonomous Memory Lifecycle Mechanisms

All six lifecycle jobs operate directly over the substrate, driven by changefeeds, cron schedules, or on-demand hooks.

| Job | Trigger | Core Responsibility | SurrealDB Substrate Mechanism | Exit Verification Gate |
|---|---|---|---|---|
| **Consolidator** | Changefeed: N new experiential rows about same `about` | Clusters repeated observations into one synthesized `consolidation`-pillar belief. Marks sources as `derived-from`. | `CHANGEFEED`, vector clustering, `linked_to` edge creation. | Test `consolidator_clusters_observations`: 3 conversation turns about editor preferences yield 1 consolidated belief. |
| **Elaborator** | Changefeed on new record insert | Asynchronously links records to named entities and authoritative documents via `linked_to`. | BM25 / HNSW neighbor search, `RELATE` edge writes. | Test `elaborator_links_entities`: An episode mentioning "Atlas" links automatically to the "Project Atlas" entity. |
| **Reflector** | Daily cron or `memory_reflect` tool | Analyzes metamemory trace edges (`recalled`), synthesizes high-level behavioral insights into `reflection`-pillar records. | Traversal over `<-recalled<-session`, trace aggregations. | Test `reflector_synthesizes_traces`: Synthesizes reflection records citing genuine historical trace queries. |
| **Dreamer** | Idle window (system quiescence) | Deduplicates near-identical records, re-levels summary hierarchies, and runs index defragmentation. | Vector similarity deduplication, tree re-balancing. | Test `dreamer_deduplication_and_tree`: Near-duplicate items merge and hierarchical summary nodes refresh. |
| **Forgetter** | Scheduled maintenance sweep | Applies Ebbinghaus power-law decay. Records past half-life without reinforcement shift to `state = 'forgotten'`. | Datetime math, salience weighting, soft-delete updates. | Test `forgetter_ebbinghaus_decay`: Un-reinforced record is marked forgotten; reinforced record survives. |
| **Reconciler** | Pre-write validation hook | Detects contradictions, handles same-stream supersession, and creates uncertainty dilemmas for cross-stream conflicts. | Entity `about` matching, `uncertain_about` edge creation. | Test `reconciler_conflict_handling`: Clashing assertions route cleanly to supersession or uncertainty dilemmas. |

---

## Wave 6 — Unified Storage Schema, Graph Relations & Retrieval Architecture

### 6.1 Complete SurrealQL Substrate Schema (DDL)

```surql
-- ============================================================================
-- 1. Canonical Record: memory_item
-- ============================================================================
DEFINE TABLE IF NOT EXISTS memory_item SCHEMAFULL
    PERMISSIONS FOR select, create, update, delete
        WHERE owner_id = $owner_id;

DEFINE FIELD IF NOT EXISTS record_id       ON TABLE memory_item TYPE string;
DEFINE FIELD IF NOT EXISTS owner_id        ON TABLE memory_item TYPE string DEFAULT 'default';
DEFINE FIELD IF NOT EXISTS workspace       ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS project         ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS content          ON TABLE memory_item TYPE string;
DEFINE FIELD IF NOT EXISTS summary          ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS pillar           ON TABLE memory_item TYPE string DEFAULT 'experiential'
    ASSERT $value IN ['authoritative', 'experiential', 'elaboration', 'reflection', 'consolidation'];
DEFINE FIELD IF NOT EXISTS category         ON TABLE memory_item TYPE string DEFAULT 'knowledge'
    ASSERT $value IN ['episodic', 'identity', 'knowledge', 'context', 'instructions', 'uncertainty', 'procedural', 'case', 'summary'];
DEFINE FIELD IF NOT EXISTS about            ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS predicate        ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS object           ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS confidence       ON TABLE memory_item TYPE float DEFAULT 0.6
    ASSERT $value >= 0.0 AND $value <= 1.0;
DEFINE FIELD IF NOT EXISTS trust            ON TABLE memory_item TYPE float DEFAULT 0.5
    ASSERT $value >= 0.0 AND $value <= 1.0;
DEFINE FIELD IF NOT EXISTS salience         ON TABLE memory_item TYPE float DEFAULT 0.5
    ASSERT $value >= 0.0 AND $value <= 1.0;
DEFINE FIELD IF NOT EXISTS source_kind      ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source_ref       ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source_span      ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS tags             ON TABLE memory_item TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS asserted_at      ON TABLE memory_item TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS valid_from       ON TABLE memory_item TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS valid_until      ON TABLE memory_item TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS supersedes       ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS state            ON TABLE memory_item TYPE string DEFAULT 'active'
    ASSERT $value IN ['active', 'uncertain', 'superseded', 'forgotten', 'archived'];
DEFINE FIELD IF NOT EXISTS trigger_when     ON TABLE memory_item TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS steps            ON TABLE memory_item TYPE option<array<object>> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS success_count    ON TABLE memory_item TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS fail_count       ON TABLE memory_item TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS level            ON TABLE memory_item TYPE option<int>;
DEFINE FIELD IF NOT EXISTS covers           ON TABLE memory_item TYPE option<string>;
DEFINE FIELD IF NOT EXISTS embedding        ON TABLE memory_item TYPE option<array<float>>;
DEFINE FIELD IF NOT EXISTS created_at       ON TABLE memory_item TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS updated_at       ON TABLE memory_item TYPE datetime DEFAULT time::now();

-- Indexes for memory_item
DEFINE INDEX IF NOT EXISTS memory_item_id        ON TABLE memory_item FIELDS record_id UNIQUE;
DEFINE INDEX IF NOT EXISTS memory_item_lookup    ON TABLE memory_item FIELDS owner_id, workspace, project, state;
DEFINE INDEX IF NOT EXISTS memory_item_about     ON TABLE memory_item FIELDS owner_id, about, state;
DEFINE INDEX IF NOT EXISTS memory_item_temporal  ON TABLE memory_item FIELDS owner_id, valid_from, valid_until;
DEFINE INDEX IF NOT EXISTS memory_item_fts       ON TABLE memory_item FIELDS content FULLTEXT ANALYZER default BM25;
DEFINE INDEX IF NOT EXISTS memory_item_hnsw      ON TABLE memory_item FIELDS embedding HNSW DIMENSION 384 DIST COSINE;

-- ============================================================================
-- 2. Graph Relations
-- ============================================================================
DEFINE TABLE IF NOT EXISTS linked_to TYPE RELATION IN memory_item OUT memory_item;
DEFINE FIELD IF NOT EXISTS kind       ON TABLE linked_to TYPE string DEFAULT 'elaborates'
    ASSERT $value IN ['elaborates', 'contradicts', 'supports', 'derives_from', 'relates'];
DEFINE FIELD IF NOT EXISTS confidence ON TABLE linked_to TYPE float DEFAULT 0.7;
DEFINE FIELD IF NOT EXISTS at         ON TABLE linked_to TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS recalled TYPE RELATION IN session OUT memory_item;
DEFINE FIELD IF NOT EXISTS query      ON TABLE recalled TYPE string;
DEFINE FIELD IF NOT EXISTS rank       ON TABLE recalled TYPE int;
DEFINE FIELD IF NOT EXISTS task       ON TABLE recalled TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE recalled TYPE string;
DEFINE FIELD IF NOT EXISTS at         ON TABLE recalled TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS uncertain_about TYPE RELATION IN memory_item OUT memory_item;
DEFINE FIELD IF NOT EXISTS at         ON TABLE uncertain_about TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS corroborated_by TYPE RELATION IN memory_item OUT memory_item;
DEFINE FIELD IF NOT EXISTS by_agent   ON TABLE corroborated_by TYPE string;
DEFINE FIELD IF NOT EXISTS at         ON TABLE corroborated_by TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE corroborated_by TYPE string;
DEFINE FIELD IF NOT EXISTS scope      ON TABLE corroborated_by TYPE string DEFAULT 'global';
DEFINE INDEX IF NOT EXISTS corroborated_by_agent ON TABLE corroborated_by FIELDS out, by_agent;

-- ============================================================================
-- 3. Swarm Blackboard Table
-- ============================================================================
DEFINE TABLE IF NOT EXISTS memory_blackboard SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS owner_id   ON TABLE memory_blackboard TYPE string;
DEFINE FIELD IF NOT EXISTS swarm_id   ON TABLE memory_blackboard TYPE string;
DEFINE FIELD IF NOT EXISTS topic      ON TABLE memory_blackboard TYPE string;
DEFINE FIELD IF NOT EXISTS key        ON TABLE memory_blackboard TYPE string;
DEFINE FIELD IF NOT EXISTS payload    ON TABLE memory_blackboard TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS written_by ON TABLE memory_blackboard TYPE string;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE memory_blackboard TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS memory_blackboard_key ON TABLE memory_blackboard FIELDS owner_id, swarm_id, topic, key UNIQUE;
```

---

### 6.2 The Single-Query Hybrid Retrieval Template (SurrealDB 4)

SurrealDB 4 evaluates semantic vector distance, BM25 full-text rank, graph topology, and metamemory traces in **one engine round-trip**:

```surql
SELECT
  record_id AS id,
  content,
  summary,
  pillar,
  category,
  confidence,
  trust,
  salience,
  source_ref,
  source_span,
  asserted_at,
  -- Semantic score: SurrealDB 4 cosine similarity [0, 1] clamped
  math::max([0.0, vector::similarity::cosine(embedding, $qvec)]) AS semantic,
  -- Lexical score: BM25 score
  search::score(1) AS lexical,
  -- Graph score: 1-hop association density (saturated)
  math::min([1.0, count(->linked_to->memory_item[WHERE state = 'active']) / 3.0]) AS graph,
  -- Metamemory trace reinforcement: access count in last 30 days
  count(<-recalled<-session[WHERE at > time::now() - 30d]) AS reinforcement
FROM memory_item
WITH HNSW, INDEX memory_item_fts
WHERE owner_id = $owner
  AND ($workspace IS NONE OR workspace = $workspace)
  AND ($project IS NONE OR project = $project)
  AND state = 'active'
  AND ($category IS NONE OR category = $category)
  AND (valid_until IS NONE OR valid_until > time::now())
  AND (content @@ $qtext OR embedding <|128,256|> $qvec)
ORDER BY DESC (
    semantic      * $w_vector +
    lexical       * $w_text +
    graph         * $w_graph +
    reinforcement * $w_reinforce +
    confidence    * $w_confidence +
    trust         * $w_trust +
    salience      * $w_salience
)
LIMIT $limit;
```

---

### 6.3 Retrieval Weight Presets Matrix

| Memory Strategy / Calling Purpose | Vector ($w_v$) | Text ($w_t$) | Graph ($w_g$) | Reinforcement ($w_r$) | Confidence ($w_c$) | Salience ($w_s$) | Filters & Category Scoping |
|---|---|---|---|---|---|---|---|
| **Working Context Assembly** | 0.00 | 0.20 | 0.10 | 0.10 | 0.30 | 0.30 | `category = 'context'`, `about = thread_id`, recency |
| **Episodic Narrative Recall** | 0.40 | 0.40 | 0.10 | 0.05 | 0.05 | 0.00 | `category = 'episodic'`, time-windowed |
| **Semantic Fact Retrieval** | 0.45 | 0.30 | 0.15 | 0.00 | 0.10 | 0.00 | `category = 'knowledge'`, tri-temporal active |
| **Procedural Recipe Lookup** | 0.60 | 0.10 | 0.00 | 0.10 | 0.20 | 0.00 | `category = 'procedural'`, `confidence >= 0.35` |
| **HippoRAG Associative Search**| 0.20 | 0.10 | 0.60 | 0.10 | 0.00 | 0.00 | Multi-hop graph expansion, unrestricted category |
| **Zettelkasten Note Walk** | 0.10 | 0.20 | 0.70 | 0.00 | 0.00 | 0.00 | `category = 'knowledge'`, `kind = 'supports'` |
| **Analogical Case Reuse** | 0.70 | 0.10 | 0.00 | 0.10 | 0.10 | 0.00 | `category = 'case'`, problem embedding KNN |
| **Safety / Anti-Pattern Screen**| 0.70 | 0.30 | 0.00 | 0.00 | 0.00 | 0.00 | `tags CONTAINS 'anti_pattern'`, `pillar = 'authoritative'` |

---

## Wave 7 — Surfaces & Access Layers

### 7.1 The Seven Canonical In-Process Tools (`phoenix-memory`)

All surfaces route through the canonical `MemorySubstrate` facade:

1. `memory_remember(content, pillar?, category?, about?, confidence?, tags?) -> record_id`
   - Validates confidence against `CALIBRATION_FLOOR` (0.35); runs reconciliation pre-screen; generates 384d embedding; stores record.
2. `memory_recall(query, limit?, category?, strategy_preset?) -> [RecallHit]`
   - Executes hybrid retrieval; writes batched `recalled` trace edges to update metamemory.
3. `memory_context(thread_id, task_horizon?) -> WorkingContextPayload`
   - Returns active scratchpad, current plan state, and recent rolling episodic context.
4. `memory_reflect(focus_topic?, time_horizon?) -> ReflectionReport`
   - Analyzes recent recall traces and generates distilled insights stored under `pillar = 'reflection'`.
5. `memory_forget(record_id, reason?) -> bool`
   - Soft-tombstones record (`state = 'forgotten'`). Provenance and trace edges remain intact for auditing.
6. `memory_upload(title, content, source_path) -> [record_id]`
   - Ingests authoritative documents; chunks and tags records with `pillar = 'authoritative'`, `trust = 1.0`.
7. `memory_inspect(record_id) -> MemoryInspectionDetail`
   - Returns full tri-temporal status, provenance chain, `linked_to` graph neighbours, and `recalled` trace history.

---

### 7.2 Model Context Protocol (MCP) Surface (`phoenix-mcp`)

- Crate: `crates/plugins/tools/phoenix-mcp/src/servers/memory_substrate.rs`
- Serves the seven canonical memory tools over JSON-RPC to external agents (Claude Desktop, external subagents, IDE sidecars).
- Enforces strict tenant separation via `PHOENIX_MEMORY_OWNER` environment partitioning.
- Replaces legacy, unmaintained v3-locked memory crates with clean SurrealDB 4 substrate connectivity.

---

### 7.3 Reactive UI / TUI Integration

- **TUI Component:** `phoenix-agent-terminal-ui` & `phoenix-tui::render::memory_tiles`.
- **Web Desktop Panel:** Memory Management tab subscribing to SurrealDB via `LIVE SELECT`.
  - Live Trace Monitor: Visualizes recall hits and reinforcement counters in real time.
  - Conflict & Uncertainty Inspector: Renders active dilemma branches with interactive human-in-the-loop resolution buttons.
  - Graph Explorer: Interactive SVG/Canvas rendering of `linked_to` semantic clusters and `about` entity relations.

---

## Wave 8 — Milestones, Verification Suite & Acceptance Gates

### 8.1 Implementation Milestones

| Milestone | Scope & Deliverables | Dependencies | Primary Verification Gate |
|---|---|---|---|
| **M1: Substrate Core** | Canonical `memory_item` schema, `SUBSTRATE_SCHEMA`, tri-temporal fields, HNSW 384d index, BM25 analyzer, basic CRUD API. | None | Test `remember_stamps_the_plan_defaults`: Idempotent schema, correct defaults, owner-isolated storage. |
| **M2: Hybrid Retrieval & Presets** | Single-query hybrid retrieval (`recall_hybrid`), SurrealDB 4 cosine sign verification, strategy weight presets. | M1 | Benchmark: One-query hybrid retrieval latency <= 50ms at 50,000 records; outperforms multi-plugin merge. |
| **M3: Trust & Verification Pillars** | Calibration floor gate (0.35), reconciliation engine (`reconcile`), separate corroboration tracking (`corroborate`), trace layer. | M1, M2 | Tests `calibration_gate_writes_uncertainty` and `reconcile_authoritative_vs_experiential`. |
| **M4: Lifecycle Job Automation** | Six background jobs: Consolidator, Elaborator, Reflector, Dreamer, Forgetter, Reconciler over changefeeds and cron. | M1-M3 | Lifecycle tests: 3 observations cluster into 1 belief; unreinforced records decay according to half-life. |
| **M5: Advanced Strategies & KGs** | Prospective triggers, procedural tracking, GraphRAG entity traversals, temporal KGs, blackboard, sensory buckets. | M1-M4 | Tests `due_intentions_fire_and_archive`, `procedural_outcomes_accumulate`, and `blackboard_roundtrip`. |
| **M6: Surfaces & Hardening** | Seven in-process tools, MCP server suite, TUI / Web LIVE SELECT reactive panel, multi-tenant stress tests. | M1-M5 | MCP client successfully executes remember/recall/reflect; UI renders live graph updates. |

---

### 8.2 Risk Register & Mitigations

1. **SurrealDB 4 Cosine Sign Convention:**
   - *Risk:* Cosine distance (`1 - similarity`) vs direct cosine similarity (`similarity`). Inverted signs produce reversed ranking.
   - *Mitigation:* `MemorySubstrate` queries `vector::similarity::cosine` directly, clamping output into `[0.0, 1.0]`. Verified by test `hybrid_recall_orders_by_similarity_then_text`.
2. **Embedded SurrealKV Engine Tenancy Fencing:**
   - *Risk:* Embedded engine lacks session `$auth` tokens; un-scoped queries could leak across users.
   - *Mitigation:* Every query in `MemorySubstrate` explicitly binds and filters `WHERE owner_id = $owner`, tested across distinct test owners in `hybrid_recall_is_scoped_by_owner_workspace_and_project`.
3. **Database Schema Sprawl:**
   - *Risk:* Plugins creating parallel tables for domain-specific memories.
   - *Mitigation:* Architectural rule and automated workspace lint ensuring only `phoenix-storage-surrealdb` defines persistent memory schemas.
4. **Changefeed Backpressure Under Heavy Load:**
   - *Risk:* High agent throughput overwhelming background lifecycle jobs.
   - *Mitigation:* Changefeed buffer queues with debouncing, batching (50 events/batch), and idle-window sleep processing (Dreamer pattern).
