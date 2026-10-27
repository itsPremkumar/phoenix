# Phoenix memory system catalog

**Source inventory date:** 2026-10-27  
**Verification:** source was inspected; this catalog does not claim that every module is activated or exercised by every runtime path.

Phoenix has one canonical memory record model and multiple orthogonal classifications. A record kind is not a plugin, storage engine, or guarantee that a specialized algorithm handles that record. For example, semantic knowledge can also be long-term, project-scoped, and temporally bounded.

## Record taxonomy (24 stable values)

| Axis | Values | Meaning |
|---|---|---|
| Cognitive tier | `working`, `episodic`, `semantic`, `procedural`, `prospective` | Current scratch state; a past experience; distilled facts; a learned procedure; an intention |
| Time horizon | `short_term`, `long_term` | Quickly fading recent material; durable consolidated material |
| Content class | `conversational`, `summary`, `goal`, `task`, `preference`, `project`, `workspace`, `agent`, `shared`, `knowledge`, `temporal` | Conversation turn; compression; goal/task; preference; project/workspace/agent knowledge; shared/external knowledge; fact with bounded validity |
| Execution | `event` | Tool or execution event |
| Meta | `sensory`, `parametric`, `reflective` | Raw input buffer; compact standing profile; note about the agent's reasoning |
| Legacy compatibility | `note`, `declarative` | Existing flat-store note and explicitly declarative memory |

These values are serialized by `MemoryType` and must remain stable. Scope, provenance,
consent, sensitivity, retention, lifecycle state, confidence, salience, importance,
and relations are separate attributes/policies, not additional record kinds.

## Which of the 20 agent-memory domains should be configurable?

All 20 are useful domains, but they are not 20 independent databases or necessarily 20
plugins. Keep the domains as stable record classifications and implement settings for
the policies that differ between them. Plugins should represent reusable engines such
as working-memory management, graph retrieval, consolidation, or failure analysis.

| # | Domain | Configure? | Phoenix state and useful policy controls |
|---:|---|---|---|
| 1 | Working memory | Yes | Implemented buffer and memory-OS config; tune byte budget, sensory capacity, promotion count, pinning and spill policy. |
| 2 | Short-term memory | Yes | Uses shared record lifecycle; add per-domain TTL/decay instead of a separate store. |
| 3 | Long-term memory | Yes | Uses durable records and consolidation; configure promotion thresholds, retention and archival. |
| 4 | Episodic memory | Yes | Turn capture exists; configure capture enablement, consent, size, retention and consolidation. |
| 5 | Semantic memory | Yes | Fact graph and semantic record type exist; configure provenance, confidence threshold, contradiction and expiry rules. |
| 6 | Procedural memory | Yes | Skill library exists; configure success/failure promotion thresholds and retirement policy. |
| 7 | Conversational memory | Yes | Conversation and summary paths exist; configure capture mode, summary cadence, scope and retention. |
| 8 | User preference memory | Yes | Preference service and profiles exist; configure explicit-versus-inferred consent, confidence and update policy. |
| 9 | Task and goal memory | Yes | Record classifications exist; integrate with task/goal repositories and configure completion, expiry and reopening rules. |
| 10 | Planning and execution memory | Yes | Run/execution history exists elsewhere in the platform; link it by stable IDs and avoid a duplicate execution ledger. |
| 11 | Tool usage memory | Yes | Tool/execution events exist; configure what is captured, secret redaction, retention and outcome feedback. |
| 12 | Experience and reflection memory | Yes | Reflection and dream systems exist; tune model use, thresholds, cadence and evidence links. |
| 13 | Failure and recovery memory | Yes | `phoenix.memory.failure_recovery` stores bounded failure/recovery lessons in canonical Event memory and links them to authoritative run history by source reference. |
| 14 | Knowledge graph memory | Yes | Bi-temporal graph, hierarchy, communities and causal traversal exist; configure extraction, confidence, traversal bounds and expiry. |
| 15 | Temporal memory | Yes | Fact validity and prospective cues exist; configure time zone, cue windows, cooldown, expiry and recurrence rules. |
| 16 | Shared multi-agent memory | Yes | Blackboard, consensus and handoff exist; configure swarm scope, read/write roles, conflict policy and audit. |
| 17 | Agent-private memory | Yes | Owner and scope isolation exist; configure allowed scopes and sharing grants, never caller-supplied owner IDs. |
| 18 | Vector and semantic search | Yes | Hybrid lexical/vector retrieval exists; configure provider/model/dimensions, source weights, candidate caps and reranking. |
| 19 | Prospective and reminder memory | Yes | Cue engine exists; configure due-time windows, cooldowns, recurrence and delivery policy. |
| 20 | Meta-memory and self-improvement | Yes | Known-unknown tracking, health, reflection and retrieval bandit exist; configure calibration thresholds, feedback and bounded exploration. |

The current configuration already has global retention, a per-type item cap, retrieval
limits, context budgets, episode capture, hybrid-search selection, consolidation and
decay switches, plus many cognition-system switches and tuning values under
`memory.cognition`. A validated `memory.type_retention_days` map now overrides the
global lifetime by stable memory type; zero means no automatic expiry, while missing
types preserve the old global-then-type-default behavior. This is an additive first
policy axis, not a complete per-domain policy object. Sensitivity/consent and sharing
policies still need a fuller typed policy object and runtime consumers. Preserve existing
globals as compatibility defaults, validate every range before activation, and document
precedence. Private memory must not be made shared by a low-trust plugin setting; sharing
is an owner/permission decision at the host boundary.

Capture and retrieval have per-type enable switches (`memory.type_capture_enabled` and
`memory.type_retrieval_enabled`). Missing entries are enabled for backward compatibility.
Disabling capture rejects new writes while retaining existing data. Disabling retrieval
filters lists, typed lists, trees, keyword search, context assembly, parametric digests,
related-record traversal, summaries, and both native and application-level hybrid recall.
The policy-aware `MemoryService::list_all` path is used by general API/CLI listings and
decay views; its excluded-type filter is applied by both SQLite and SurrealDB adapters.
Overview counts and graph-edge reads also omit disabled categories and edges touching
records hidden by retrieval policy.
Direct ID lookup remains available to preserve explicit record-management workflows.
These switches do not grant cross-owner access and do not purge or rewrite stored records.
The cognition service receives the same maps and enforces them on stream/context reads,
graph ingestion and recall, sensory/working state, profiles, prospective cues, procedural
skills, shared blackboard/handoff, reflection, and cognition memory tools. Explicit
portable import/export and low-level repository operations remain maintenance boundaries;
they need separate operator-permission and policy semantics before being gated.

`MemoryService::update_retention_policy` and `update_type_access_policies` replace their
policy families on shared state, so existing service and cognition clones observe the
changes. `AgentRunner::update_memory_retention_policy` and
`update_memory_type_access_policies` update the runner's config and runtime services,
allowing a host to apply a validated reload without reconnecting SurrealDB or rebuilding
plugins. The CLI file watcher is not currently registered with a running `AgentRunner`;
the host must call these methods after accepting a reload. Existing records are not
rewritten by a policy update: new expiry applies to future writes, while existing expiry
changes require an explicit migration or maintenance operation.

New memory runtime constructors should use
`MemoryService::with_configured_policy(&config.memory)` before attaching an embedder.
This single entry point applies global and per-type retention, capture and retrieval
switches, and decay consistently across agent, API, CLI, and plugin-host construction.

Example:

```toml
[memory.type_retention_days]
working = 1
episodic = 180
preference = 3650
prospective = 30

[memory.type_capture_enabled]
sensory = false

[memory.type_retrieval_enabled]
sensory = false
```

## Existing `phoenix-memory` capabilities

| Capability | Existing source implementation | Plugin/status notes |
|---|---|---|
| Canonical record service | Add/read/update/invalidate/deduplicate through `MemoryService` and `MemoryRepository` | Core plugin; owner-scoped consumers must bind to an authorized service |
| Lexical retrieval | Full-text search | Used by hybrid retrieval |
| Vector retrieval | Embed/query vector candidates | Used by hybrid retrieval; configured embedder behavior needs explicit error-path review |
| Hybrid ranking | Lexical/vector candidate fusion using Reciprocal Rank Fusion, signal scoring, optional relation traversal | Retrieval plugin now publishes `HybridRetriever`; candidate-source and fusion contributions remain future work |
| Trust reranking | Deterministic confidence/uncertainty ordering | New lifecycle-managed reranker contribution; not selected by default |
| Context assembly | Type-aware bounded context and untrusted-data framing | Existing context service plugin |
| Consolidation | Promotion, merge, contradiction, reviewed proposals, expiry and dream report | Existing consolidation service plugin |
| Epistemic reasoning | Beliefs, claims, experiences, belief revision | Existing specialist service plugin |
| Multi-agent consensus | Agreement/divergence across statements | Existing specialist service plugin |
| Consequence simulation | Prospective consequence reasoning | Existing specialist service plugin |
| Evidence grounding | Claim-to-evidence references | Existing specialist service plugin |
| Preferences | Preference records and service | Existing specialist service plugin |
| Failure/recovery memory | Bounded Event-memory lessons with run-history source references, secret scrubbing, and hybrid recall | `phoenix.memory.failure_recovery`; automatically captures ordinary failed tool outputs best-effort |
| Summarization | Extractive/model summarizer interface and summary service | Existing specialist service plugin |
| Decay | Type-aware decay curves and assessments | Existing specialist service plugin |
| Integrity repair | Sentinel checks and repair | Existing specialist service plugin |
| Operations | Health report, benchmark, backup and restore | Existing specialist service plugins; runtime permission and route coverage still need audit |

## Existing `phoenix-cognition` systems

| Module | System |
|---|---|
| `graph` | Bi-temporal entity knowledge graph, matching and invalidation |
| `hippo` | HippoRAG-style personalized PageRank and multi-hop recall |
| `communities` | Label-propagation communities over graph facts |
| `zettel` | A-MEM/Zettelkasten linking and memory evolution |
| `stream` | Memory-stream scoring from recency, importance and relevance |
| `reflection` | Reflection tree |
| `forgetting` | Ebbinghaus decay, SM-2 scheduling and capacity eviction |
| `bandit` | UCB1 selection over retrieval arms |
| `affect` | Mood state and mood-congruent recall bias |
| `metamemory` | Calibration, known unknowns and memory health insights |
| `prospective` | Cue-triggered intention retrieval |
| `blackboard` | Shared swarm memory with write policies |
| `profiles` | Distilled entity, user, bot and project profiles |
| `sensory` | In-process sensory/echoic ring buffer |
| `working` | Paged working set with pinning and spill behavior |
| `handoff` | Memory snapshots passed between agents |
| `dream` | Sleep-time memory orchestration |
| `causality` | Causal relationships |
| `hierarchy` | Hierarchical memory organization |
| `skills` | Reusable procedural skills |
| `tomind` | Theory-of-mind representations |
| `tools` | Cognition tool integration |
| `compress` | Cognition-specific compression |
| `repo` | Typed cognition persistence access |
| `service` / `os` | Cognition facade and memory OS coordination |

The cognition crate source describes SurrealDB tables as its durable authority, but
activation and integration must be verified at each runtime boundary before those
claims are treated as production guarantees.

## Target plugin categories

- `memory/storage`: canonical store, schema lifecycle, scopes and transactions.
- `memory/retrieval`: lexical, vector, graph, temporal, prospective and working-set
  candidate sources.
- `memory/fusion`: RRF and later weighted fusion implementations.
- `memory/reranking`: trust, utility, diversity, recency and model-based rerankers.
- `memory/context`: selection, budget, compression and evidence framing.
- `memory/capture`: explicit writes, turn capture, tool outcomes and feedback.
- `memory/lifecycle`: consolidation, promotion, contradiction, decay, forgetting,
  expiry, revocation and repair.
- `memory/cognition`: graph, belief, reflection, prospective cues, profiles, affect,
  handoff and swarm coordination.
- `memory/operations`: health, benchmark, backup/restore, import/export and migrations.

Only cohesive algorithms and lifecycle capabilities should be independently activated.
The 24 record kinds stay typed data. All plugins share the canonical repository and
must retain owner isolation, provenance, consent, and reversible data handling.

## Current source organization and plugin composition

The flat `phoenix-memory/src` modules have been moved into `core/`, `retrieval/`,
`context/`, `lifecycle/`, `cognition/`, `operations/`, and `plugins/`. The public root
module paths remain available through `#[path]` declarations, avoiding source API
breakage. The higher-order algorithms live in the separately packaged
`phoenix-cognition` crate and are grouped under `graph/`, `retrieval/`, `agent_state/`,
`coordination/`, and `maintenance/`; it likewise retains its established module paths.

The cognition plugin family now includes typed capability services for context
assembly, completed-turn capture, dream maintenance, sensory/working memory,
tool-facing memory search, knowledge-graph operations, prospective cues, swarm
blackboard, agent handoffs, profiles, metamemory, affect, retrieval-bandit selection,
hippocampal recall, communities, hierarchy, reflection, forgetting, and procedural
skills. Each depends on
`phoenix.memory.cognition` and wraps a clone of its shared `CognitionService`, so
those capabilities share its engine, repository, and in-process agent state. The
agent loop resolves and uses the context, capture, and dream services; the remaining
capabilities are exposed for host consumers. The existing root plugin and service
stay available for compatibility. This source composition is not yet compiled or
tested.

The plugin family also exposes memory OS coordination, causal graph traversal,
Zettelkasten linking/evolution, query-aware compression, portable import/export,
memory-tool dispatch, and theory-of-mind collaborator models. Tool dispatch derives the owner scope from its bound service,
never from model-provided arguments. Portable import uses the existing conservative
merge behavior, and export/import operate on the existing cognition bundle format.
Configured query-embedding failures now surface as typed search errors. Optional
context lanes retain best-effort behavior, but skipped graph, profile, unknown, or
embedding lanes emit diagnostic logs rather than silently appearing empty.

| Plugin ID | Service ID | Capability |
|---|---|---|
| `phoenix.memory.cognition.context` | `phoenix.cognition.context` | Bounded cognition context assembly |
| `phoenix.memory.cognition.capture` | `phoenix.cognition.capture` | Completed-turn ingestion |
| `phoenix.memory.cognition.dream` | `phoenix.cognition.dream` | Sleep-time maintenance |
| `phoenix.memory.cognition.working` | `phoenix.cognition.working` | Sensory and working-memory buffers |
| `phoenix.memory.cognition.search` | `phoenix.cognition.search` | Tool-facing memory-stream search |
| `phoenix.memory.cognition.graph` | `phoenix.cognition.graph` | Graph ingestion, entity lookup, neighborhood retrieval |
| `phoenix.memory.cognition.prospective` | `phoenix.cognition.prospective` | Due-cue firing |
| `phoenix.memory.cognition.blackboard` | `phoenix.cognition.blackboard` | Scoped swarm-board read, search, and write |
| `phoenix.memory.cognition.handoff` | `phoenix.cognition.handoff` | Create, list, and consume agent handoffs |
| `phoenix.memory.cognition.profile` | `phoenix.cognition.profile` | Profile retrieval, fact distillation, summarization |
| `phoenix.memory.cognition.metamemory` | `phoenix.cognition.metamemory` | Known-unknown tracking and health reports |
| `phoenix.memory.cognition.affect` | `phoenix.cognition.affect` | Persisted affect state |
| `phoenix.memory.cognition.bandit` | `phoenix.cognition.bandit` | Retrieval-strategy selection and feedback |
| `phoenix.memory.cognition.hippo` | `phoenix.cognition.hippo` | Personalized PageRank graph expansion |
| `phoenix.memory.cognition.communities` | `phoenix.cognition.communities` | Graph community detection |
| `phoenix.memory.cognition.hierarchy` | `phoenix.cognition.hierarchy` | Hierarchical memory search and distillation |
| `phoenix.memory.cognition.reflection` | `phoenix.cognition.reflection` | Reflection-tree growth |
| `phoenix.memory.cognition.forgetting` | `phoenix.cognition.forgetting` | Ebbinghaus decay sweep |
| `phoenix.memory.cognition.skills` | `phoenix.cognition.skills` | Procedural skill learning and outcome lifecycle |
| `phoenix.memory.cognition.memory_os` | `phoenix.cognition.memory_os` | Sensory promotion, working-set residency and durable spill coordination |
| `phoenix.memory.cognition.causality` | `phoenix.cognition.causality` | Causal facts, forward chains and root-cause walks |
| `phoenix.memory.cognition.zettelkasten` | `phoenix.cognition.zettelkasten` | Note linking and neighbor evolution |
| `phoenix.memory.cognition.compression` | `phoenix.cognition.compression` | Query-aware context compression using configured cognition model adapter |
| `phoenix.memory.cognition.portable` | `phoenix.cognition.portable` | Versioned cognition export and conservative import |
| `phoenix.memory.cognition.tools` | `phoenix.cognition.tools` | Memory tool inventory and owner-bound dispatch |
| `phoenix.memory.cognition.theory_of_mind` | `phoenix.cognition.theory_of_mind` | Owner-scoped collaborator models, reliability observations and routing table |
| `phoenix.memory.failure_recovery` | `phoenix.memory.failure_recovery.service` | Bounded failure/recovery lessons linked to execution history and recalled from canonical Event memory |

## Source-level plugin boundary added

The retrieval extension uses stable IDs `phoenix.memory.reranker.registry`,
`phoenix.memory.reranker.trust`, and the existing `phoenix.memory.retrieval`. The
registry rejects duplicate IDs and unregisters only the exact contributing instance.
Retrieval settings accept `{"reranker":"none"}` or a
`phoenix.memory.reranker.*` contribution ID. Empty settings preserve current ranking;
missing selected contributions return an unavailable error at retrieval time. This
source has not been compiled or tested in this work stage.

## Planned but not claimed complete

Independent lexical/vector/graph source plugins, selectable fusion, per-plugin
timeouts and tracing, route-wide host-service resolution, cognition subsystem plugin
boundaries, and end-to-end SurrealDB/recovery verification remain subsequent stages.
Spatial memory and DiskANN require capability checks and concrete use cases before
they become production plugin claims. They are not counted as existing implemented
systems in this inventory.
