# Memory Systems in the Phoenix Project + The Complete Taxonomy of AI Agentic Memory

**Scope:** (1) What memory systems actually exist *in this project* (Phoenix), enumerated from source. (2) The exhaustive, theory-complete list of every memory type an AI agent / agentic system can have, organized by orthogonal axes so nothing is double-counted.

---

## PART 1 — Memory systems available IN THIS project (Phoenix)

Phoenix is a Rust-first autonomous-agent platform. Its memory layer is **not one thing** — it is several cooperating subsystems. Below are the concrete systems found in the repository, grouped by whether they are *built into Phoenix* or *reference architectures that inform it*.

### 1A. Phoenix-native memory subsystems (the ones you can actually use)

| # | Subsystem (crate / module) | What it is | Memory types it provides |
|---|---|---|---|
| 1 | **`phoenix-memory` :: `MemoryService`** | The core typed memory engine. 27-variant `MemoryType` enum, 5 cognitive `Tier`s, plus belief/experience/preference/summary workflows, consolidation, decay, proposals, conflicts, provenance, reconciliation, semantic/vector/BM25 retrieval. | Working, ShortTerm, LongTerm, Episodic, Semantic, Procedural, Prospective, Reflective, Sensory, Conversational, Summary, Goal, Task, Preference, Project, Workspace, Agent, Shared, Knowledge, Temporal, Event, Parametric, Note, Declarative, Belief, Experience |
| 2 | **`phoenix-letta` (Letta / MemGPT layer)** | A MemGPT-style "memory the agent *owns*". Core memory **blocks** (`persona`, `human`, `project`), a **MemFS** memory filesystem, a git-backed **archival memory** with history/diff, a background **dreaming** consolidation pass, subagents, and transcript **message search**. | Core/standing blocks, Archival memory, Recall memory, Conversation-search memory, Dreamed/consolidated memory |
| 3 | **`phoenix-storage-surrealdb`** | The durable store behind everything. Provides the *substrate* memory kinds: graph/relational memory (record links + `RELATE`), vector/embedding memory (HNSW), temporal/tri-temporal memory (`observed_at`/`valid_from`/`valid_to`), lexical BM25 memory, hybrid RRF retrieval, and recall/decision/response **traces**. | Graph memory, Vector memory, Temporal memory, Lexical memory, Trace/lineage memory |
| 4 | **Context-window archive / compaction** | `ContextWindowRepository`: bounded archive of trimmed context so the live window stays finite; searchable and prunable. | Compressed/summarized context memory |
| 5 | **Conversation / thread repository** | Full transcript of every message, across every thread and agent; the canonical source evidence memory. | Transcript / episodic source memory |
| 6 | **Semantic / response cache** | Optional reuse of answers while cited facts stay current; invalidated by memory-ID dependency changes. | Cache memory |
| 7 | **`phoenix-learning` + `phoenix-evolution` + `phoenix-skill-evolution`** | Self-improvement subsystem: learns from outcomes, evolves behavior, and version-controls skills. | Reflective memory, Procedural/skill memory |
| 8 | **`phoenix-codegraph` / knowledge graph** | Code and concept knowledge graph with typed edges. | Relational / graph memory |
| 9 | **`phoenix-checkpoint`** | Snapshot of agent run state for resume/recovery. | State/checkpoint memory |
| 10 | **`phoenix-recipes`** | Reusable step-by-step procedure library. | Procedural / playbook memory |
| 11 | **Swarm / multi-agent (`phoenix-swarm`, `phoenix-supervisor`, `phoenix-harness`)** | Shared task/goal/run/approval state across agents. | Shared / collective memory |

> **Count:** Phoenix *natively* ships **11 distinct memory subsystems** (rows 1–11). The `phoenix-memory` engine alone defines **≈27 typed memory categories** plus **5 cognitive tiers** and **2 belief/experience workflows**.

### 1B. Reference architectures present in the repo (design influences, not built into Phoenix)

These live under `*-reference/` folders and are *studied*, not compiled into Phoenix. Each carries its own memory paradigm:

| Reference | Known memory paradigm it contributes |
|---|---|
| `letta-reference` | MemGPT: core blocks + archival + recall memory, sleep-time compute |
| `graphrag-reference` | Knowledge-graph memory, entity memory, community-summary memory |
| `hermes-reference` | Long-horizon agent memory / function-calling state |
| `goose-reference` | Working-context memory, tool-result buffering |
| `agensh-reference`, `jcode-reference`, `harness2-reference` | Session/scratch memory, task-state memory |
| `opencrabs`, `ironclaw`, `terax`, `swarms-rs`, `alpha` (cited in docs) | Swarm/shared memory, checkpointer memory, hierarchical memory |

### 1C. Phoenix's own "Types of memory" master list (from `docs/phoenix-ai-agent-complete-feature-master-list.md`, §1.1)

This is the project's *intended* functional taxonomy — **13 types**:
1. Working memory 2. Short-term memory 3. Long-term memory 4. Episodic memory 5. Semantic memory 6. Procedural memory 7. Prospective memory 8. Reflective memory 9. Social & collaboration memory 10. Project memory 11. Spatial & temporal memory 12. Negative memory 13. Confidence & uncertainty memory

### 1D. Phoenix's 5 cognitive `Tier`s (from `crates/phoenix-storage/src/cognitive.rs`)

`Episodic · Semantic · Procedural · Working · Prospective` — these are the *cognitive-science* backbone the 27 `MemoryType`s are classified into.

---

## PART 2 — The COMPLETE list of every possible memory type for an AI agent / agentic system

Memory can be sliced many ways. To give "all possible types" without double counting, classify by **orthogonal axes**. A real system picks one option from each axis; the cross-product is the full design space.

### Axis A — By timescale / duration (how long it lives)

| Code | Type | Lifetime | Example |
|---|---|---|---|
| A1 | **Sensory / perceptual buffer** | Milliseconds–seconds | Raw token stream, image frame being encoded |
| A2 | **Working memory** | One turn / active context window | Current prompt, scratchpad, tool-call state |
| A3 | **Short-term memory** | One session / episode | Recent turns, current-session decisions, temp prefs |
| A4 | **Long-term memory** | Persistent across sessions | Facts, user prefs, project knowledge |
| A5 | **Permanent / archival memory** | Never expires unless purged | Legal docs, signed commitments, code of record |

### Axis B — By cognitive-science kind (Tulving + agentic extensions)

| Code | Type | Holds |
|---|---|---|
| B1 | **Episodic memory** | Specific events: "what happened when" (timestamps, sequence, outcomes) |
| B2 | **Semantic memory** | General facts, concepts, definitions, world knowledge |
| B3 | **Procedural memory** | *How* to do things: skills, workflows, tool strategies |
| B4 | **Prospective memory** | Future intentions: reminders, scheduled follow-ups, triggers |
| B5 | **Reflective memory** | Lessons learned, mistakes, strategy changes, post-hoc analysis |
| B6 | **Affective / emotional memory** | Tone, sentiment, relationships, "how the user felt" (for rapport) |
| B7 | **Declarative memory** | Explicit stated knowledge (overlaps B1–B3 but emphasizes "told, not inferred") |

### Axis C — By content / function (what the memory is *about*)

| Code | Type | Contents |
|---|---|---|
| C1 | Factual / knowledge memory | Entities, relationships, documentation |
| C2 | Conversational memory | Dialogue turns, chat history |
| C3 | Summary memory | Compressed/abstracted context, digests |
| C4 | Preference memory | User likes/dislikes, style, consent settings |
| C5 | Self / persona memory | Agent's own identity, role, operating rules (`persona`, `human`, `project` blocks) |
| C6 | Goal / intention memory | Objectives, commitments, plans |
| C7 | Task / plan memory | Steps, dependencies, status, unfinished work |
| C8 | Belief memory | Model's current (uncertain) view of world/agent state |
| C9 | Experience / outcome memory | What worked/failed, evidence, replays |
| C10 | Project memory | Architecture, decisions, bugs, build/test history |
| C11 | Social / collaboration memory | Agent roles, handoffs, team decisions, comms |
| C12 | Negative / avoidance memory | Failed approaches, unsafe commands, "do NOT reuse" |
| C13 | Spatial / structural memory | File/dir/repo layout, code topology |
| C14 | Temporal memory | Timelines, deadlines, dependencies, ordering, expiry |
| C15 | Confidence / uncertainty memory | Source reliability, conflicts, calibration |
| C16 | Parametric / config memory | Model IDs, adapter versions, tool config, embeddings |
| C17 | Event memory | Discrete occurrences / log-style records |
| C18 | Note / scratch memory | Free-form jottings, temporary hypotheses |

### Axis D — By representation / storage substrate (how it is *stored*)

| Code | Type | Mechanism |
|---|---|---|
| D1 | **Symbolic / structured memory** | Tables, triples, SQL rows, JSON facts |
| D2 | **Vector / embedding memory** | Dense embeddings + ANN (HNSW/DISKANN) for similarity |
| D3 | **Graph / relational memory** | Knowledge graph, typed edges, multi-hop traversal |
| D4 | **Document / chunk memory (RAG)** | Passages, retrieved context windows |
| D5 | **Key–value / slot memory** | Scratchpad, named slots, parameter stores |
| D6 | **File / filesystem memory (MemFS)** | Memory-as-files with hierarchy + git history |
| D7 | **Temporal / tri-temporal memory** | `observed_at` / `known_at` / `valid_from`–`valid_to` intervals |
| D8 | **Provenance / trace memory** | Source spans, lineage, audit trails, recall/decision traces |
| D9 | **Cache memory** | Semantic cache, response cache, KV result cache |
| D10 | **Episodic replay buffer** | Trajectories for RL / reflection / fine-tuning |
| D11 | **Bloom / count-min memory** | Probabilistic frequency/skip memory (dedup, "seen before") |
| D12 | **Attention / context-window memory** | The live prompt itself as volatile memory |

### Axis E — By scope / ownership (who can see it)

| Code | Type | Boundary |
|---|---|---|
| E1 | **Private agent memory** | One agent only |
| E2 | **Shared / collective memory** | Swarm / team / multi-agent common store |
| E3 | **Scoped memory** | Filtered by owner / workspace / project / session |
| E4 | **Global / cross-user memory** | System-wide, permission-gated |

### Axis F — By learning lifecycle / process (how it *changes*)

| Code | Type | Process |
|---|---|---|
| F1 | **Consolidation memory** | Dreaming/background pass that merges, promotes, expires |
| F2 | **Compiled / proceduralized memory** | Explicit knowledge turned into fast skill/habit |
| F3 | **Decaying / forgetting memory** | Time-based relevance decay and expiration |
| F4 | **Reinforced memory** | Strengthened on use/acceptance |
| F5 | **Reconciled / conflict memory** | Competing sources kept as uncertainty, not last-write-wins |
| F6 | **Proposed / pending memory** | LLM-inferred facts held for human/agent approval |

---

## GRAND UNIFIED LIST (every distinct memory *type* name, de-duplicated)

If you want one flat list of *named memory types* an agentic system can implement, here it is (≈50 entries, each maps to the axes above):

1. Sensory buffer · 2. Working memory · 3. Short-term memory · 4. Long-term memory · 5. Archival/permanent memory · 6. Episodic memory · 7. Semantic memory · 8. Procedural memory · 9. Prospective memory · 10. Reflective memory · 11. Affective/emotional memory · 12. Declarative memory · 13. Factual/knowledge memory · 14. Conversational memory · 15. Summary memory · 16. Preference memory · 17. Self/persona memory · 18. Goal/intention memory · 19. Task/plan memory · 20. Belief memory · 21. Experience/outcome memory · 22. Project memory · 23. Social/collaboration memory · 24. Negative/avoidance memory · 25. Spatial/structural memory · 26. Temporal memory · 27. Confidence/uncertainty memory · 28. Parametric/config memory · 29. Event memory · 30. Note/scratch memory · 31. Symbolic/structured memory · 32. Vector/embedding memory · 33. Graph/relational memory · 34. Document/chunk (RAG) memory · 35. Key–value/slot memory · 36. File/filesystem (MemFS) memory · 37. Tri-temporal memory · 38. Provenance/trace memory · 39. Cache memory · 40. Episodic replay buffer · 41. Probabilistic/bloom memory · 42. Attention/context-window memory · 43. Private memory · 44. Shared/collective memory · 45. Scoped/owner memory · 46. Global memory · 47. Consolidation memory · 48. Compiled/proceduralized memory · 49. Decaying/forgetting memory · 50. Reinforced memory · 51. Reconciled/conflict memory · 52. Proposed/pending memory.

---

## How Phoenix maps onto the universal taxonomy

| Phoenix artifact | Universal types it implements |
|---|---|
| `MemoryType` enum (27) | A2–A4, B1–B5, C1–C18 (most of them) |
| `Tier` enum (5) | B1–B4 + A2 (Episodic/Semantic/Procedural/Prospective/Working) |
| `phoenix-letta` blocks | C5 (persona/self), C3 (summary), D6 (MemFS), D8 |
| `phoenix-storage-surrealdb` | D1–D3, D7, D8, D9 (graph/vector/temporal/lexical/trace) |
| Consolidation/dreaming | F1, F3, F4, F5, F6 |
| Belief/Experience workflows | C8, C9, B5 |
| Swarm/supervisor | E2 (shared), C11 (social) |
| Negative/avoidance | C12 |
| Confidence/uncertainty | C15, F5 |

**Bottom line:** Phoenix already implements the large majority of the universal list natively — the only universal types it does *not* emphasize are A1 (sensory buffer), B6 (affective), D10/D11 (replay buffer, bloom), and E4 (global cross-user). Everything else is present in `phoenix-memory`, `phoenix-letta`, or `phoenix-storage-surrealdb`.

---

### Sources (all in-repo)
- `crates/plugins/memory/phoenix-memory/src/types.rs` — `MemoryType` enum (27 variants)
- `crates/phoenix-storage/src/cognitive.rs` — `Tier` enum (5 cognitive tiers)
- `docs/phoenix-ai-agent-complete-feature-master-list.md` — §1.1 "Types of memory" (13 functional types)
- `docs/LETTA_CODE_LAYER.md` — MemGPT-style blocks, MemFS, dreaming
- `docs/SURREALDB_AGENT_MEMORY_LOCAL_GUIDE.md` & `docs/PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md` — graph/vector/temporal/trace memory design
- `*-reference/` folders — Lettia, GraphRAG, Hermes, Goose, agensh, jcode, harness2 reference paradigms
