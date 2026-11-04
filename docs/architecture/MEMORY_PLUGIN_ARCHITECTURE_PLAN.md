# Phoenix memory plugin architecture

**Status:** memory and cognition source organized by feature folders; reranker and cognition capability plugin source wired 2026-10-27; explicit cognition embedding errors, optional-lane diagnostics, per-type retention configuration, and failure/recovery capability added; not compiled or tested  
**Primary store:** one owner-scoped `MemoryRepository` over the selected database; SurrealDB is the server's intended primary backend.  
**Compatibility:** stable `MemoryType` wire names, existing memory records, API routes, CLI commands, and the shared SurrealDB schema remain authoritative.

## 1. Current architecture

Phoenix already has a substantial memory implementation. The work is to make its
strategy boundaries genuinely composable and lifecycle-managed, not to replace the
store or make a plugin for every helper function.

| Layer | Existing implementation | Current plugin boundary / gap |
|---|---|---|
| Canonical records | `phoenix-memory::MemoryService` over `phoenix-storage::MemoryRepository`; owner-scoped repository adapters | `phoenix.memory.core` publishes the shared service. This remains the one durable authority. |
| Record taxonomy | 24 stable `MemoryType` values in `types.rs`: working, episodic, semantic, procedural, prospective, short/long term, conversational, summary, goal, task, preference, project, workspace, agent, shared, knowledge, temporal, event, sensory, parametric, reflective, note, declarative | Values are classifications and lifecycle metadata, not 24 independent databases or empty services. Keep serialized names stable. |
| Policy and lifecycle | Provenance, consent, sensitivity, retention, state, confidence, salience, importance, reinforcement and forgetting policy in `policy.rs`, `types.rs`, `decay.rs` | Mostly intrinsic shared record policy; selected lifecycle actions have plugins, but interfaces are not uniformly contribution-based. |
| Retrieval | Lexical FTS, vector search, Surreal native hybrid recall, reciprocal-rank fusion, signal scoring, optional `Reranker`, graph expansion and recall reinforcement in the retrieval module | `phoenix.memory.retrieval` publishes `HybridRetriever`; a lifecycle-managed reranker registry and Trust contribution are now composed, and retrieval settings can select a reranker ID. Candidate-source and fusion strategies are not independently registered yet. |
| Context | `ContextAssembler` with type-aware budgeting and untrusted-data framing | `phoenix.memory.context` publishes the service and consumers rebind it to the request owner's memory service. |
| Consolidation | Promotion, merge, contradiction, reviewed proposals, expiry, dreaming | `phoenix.memory.consolidation` publishes `ConsolidationService`; additional contributor policies should be added only with real callers and preserved review semantics. |
| Memory systems | Epistemic belief revision, consensus, prospective consequence simulation, evidence grounding, repair, summarization, health, backup/restore, benchmark, decay | `MemoryPlugin::builtin_plugins` exposes these as services over the shared store. Some API/agent call sites still construct equivalent services directly; migration must preserve compatibility compositions while making host-composed paths resolve the active plugin. |
| Cognition | `phoenix-cognition` modules include graph/facts, hippocampal retrieval, communities, Zettelkasten links, memory stream, reflection, forgetting, bandit, affect, metamemory, prospective cues, profiles, handoffs, sensory buffer, working pages, dream and cognition service | A separate feature family with its own Surreal schema; it must depend on and share the canonical memory/database handles rather than duplicate base memory records. Existing config gate and lifecycle plugin are preserved. |
| Storage | SQLite compatibility repository and SurrealDB tables for canonical records, vectors, relations, summaries, preferences, proposals/conflicts, trace and cognition projections | Additive schema changes only. Any derived projection must retain provenance to canonical records and be rebuildable or explicitly documented as authoritative. |

## 2. Target organization

### Physical source layout

The memory crate's implementation has been moved into feature folders. `#[path]`
declarations in `phoenix-memory/src/lib.rs` preserve its existing public module paths:

```text
crates/plugins/memory/phoenix-memory/src/
  core/                          # records, policy and service
  retrieval/                     # hybrid retrieval and retrieval benchmark
  context/                       # context selection and budget
  lifecycle/                     # consolidation, decay and repair
  cognition/                     # beliefs, consensus, consequence, grounding, preferences, summaries
  operations/                    # health, backup and restore
  plugins/                       # memory plugin lifecycle and strategy registry
```

The higher-order cognition source is separately organized by feature inside
`phoenix-cognition/src/`, also preserving the public module paths:

```text
crates/compat/utilities/phoenix-cognition/src/
  core/           # stable domain types and CognitionService facade
  context/        # query-aware compression and bounded context helpers
  graph/          # entity graph, causality, communities, hierarchy
  retrieval/      # HippoRAG, stream scoring, bandit, Zettelkasten evolution
  agent_state/    # affect, metamemory, sensory buffer, working set
  coordination/  # blackboard, handoff, theory of mind
  maintenance/    # dream, forgetting, profiles, reflection, skills
  operations/     # portable memory bundles and recovery-facing operations
  plugins/        # lifecycle-managed service adapters and composition
  storage/        # typed cognition repository over shared SurrealDB
  interfaces/     # model/tool-facing memory API
  lib.rs          # stable crate facade
```

The packages cannot simply be collapsed today: `phoenix-storage-surrealdb` depends on
`phoenix-memory` to use memory-domain types, while `phoenix-cognition` depends on
`phoenix-storage-surrealdb`. Making the memory crate own cognition directly would form
`phoenix-memory -> phoenix-storage-surrealdb -> phoenix-memory`. The current physical
organization keeps those dependency edges valid. A future single-crate merge requires
first extracting storage-neutral memory contracts (including serialized proposal types
and embedding contracts) into a lower-level crate, removing the storage backend's
dependency on the memory service, and then migrating cognition behind compatibility
re-exports. That dependency extraction is a deliberate migration stage, not a folder
move, and must be verified before changing package ownership. Both storage crates remain
the database authority; no cognition module may open a competing store.

Keep five independent axes. A record type must not choose its storage engine, and a
retrieval strategy must not decide whether a record is trusted or permitted.

1. **Records and representations:** stable type/kind, typed projection, provenance,
   source links, temporal validity, privacy and owner scope.
2. **Retrieval candidates:** lexical/BM25, vector/ANN, exact-key, graph-neighbor,
   temporal, working-set, prospective-cue and conversation/session sources.
3. **Fusion and ranking:** RRF or configured weighted fusion, memory-signal scoring,
   graph/recency/utility bias, optional reranking, and evidence-bearing score details.
4. **Capture and lifecycle:** explicit write, turn capture, reinforcement, outcome
   feedback, consolidation proposals, promotion, contradiction, decay, expiry, forget,
   backup and restore.
5. **Cognition and context:** working/sensory buffers, episodic/semantic/skill graph,
   reflections, profiles, prospective cues, multi-agent blackboard, context selection,
   compression and bounded rendering.

Plugin categories and stable IDs:

| Category / subcategory | Stable contribution examples | Host-owned responsibility |
|---|---|---|
| `memory / storage` | `phoenix.memory.core`, `phoenix.memory.cognition` | owner isolation, transactions, schema lifecycle, canonical identity and data integrity |
| `memory / retrieval` | `phoenix.memory.retrieval`, `phoenix.memory.retrieval.lexical`, `phoenix.memory.retrieval.vector`, `phoenix.memory.retrieval.graph`, `phoenix.memory.retrieval.temporal` | query validation, owner/scope filtering, candidate bounds, cancellation, trace and error policy |
| `memory / reranking` | `phoenix.memory.reranker.trust`, future model/utility rerankers | permission to read candidate evidence, deadline, output validation and deterministic tie handling |
| `memory / fusion` | `phoenix.memory.fusion.rrf`, future weighted/learned fusion | validate scores and weights; retain score provenance |
| `memory / context` | `phoenix.memory.context`, future compression and budget strategies | token/byte ceiling, untrusted-data framing and source references |
| `memory / lifecycle` | `phoenix.memory.consolidation`, `phoenix.memory.decay`, `phoenix.memory.repair`, future forgetting/capture policies | retention, consent, reversible proposals, audit, deletion and recovery |
| `memory / cognition` | epistemic, consensus, consequence, grounding, summarization, prospective, working, sensory, reflection, graph, profiles, handoff and blackboard capabilities | share the canonical repository; do not make projections competing sources of truth |
| `memory / operations` | health, benchmark, backup/recovery, migration/import/export | operator authorization, bounded jobs, checksums, validation and observability |

Only an algorithm or cohesive lifecycle capability gets its own plugin. The 24 record
types remain typed data with named policies; plugins may contribute validators and
projections without turning each enum variant into a no-op plugin.

## 3. Configuration and extension contracts

- Every plugin has a stable ID, category/subcategory, typed settings validation,
  explicit dependencies, requested permissions, health check and lifecycle.
- Memory policy retains the legacy global lifetime and accepts additive per-type
  `memory.type_retention_days` overrides. Zero is explicitly no automatic expiry;
  omitted entries inherit the legacy global setting and then the built-in type policy.
  The map is validated against stable memory type wire names before runtime startup.
  `memory.type_capture_enabled` and `memory.type_retrieval_enabled` are additive per-type
  switches; omitted types remain enabled. Disabled capture rejects writes without
  deleting records. Disabled retrieval is enforced by the canonical memory service,
  context/parametric assembly, tree/list/search paths, and both hybrid recall paths.
  The same maps are passed into cognition for its main stream/context, graph, working,
  profile, prospective, procedural, shared, reflection and model-tool operations.
  Portable import/export and low-level repository access remain explicit maintenance
  boundaries that need operator-permission semantics before type-level gating.
  Explicit ID reads remain available for record-management compatibility. Access-switch
  changes and retention changes can update shared service views atomically per policy
  family; the file watcher is not currently wired to a live runner. Consent/sensitivity,
  owner sharing grants, and remaining cognition-specific tables still need separate
  policy designs.
- `phoenix.memory.failure_recovery` stores bounded failure/recovery lessons as canonical
  Event memory and references the authoritative run history by source ID. The plugin
  is host-composed, its service is injected into the agent runtime, and ordinary tool
  results flagged as errors are captured best-effort. Approval exits and failures
  before a tool result exists need separate coverage; this source path is not compiled
  or integration-tested yet.
- Strategy contributions have their own stable contribution IDs and typed interfaces.
  Registry insert/remove operations reject duplicates and remove only the registering
  instance. A disabled configured strategy is an explicit unavailable capability.
- Retrieval settings identify selected strategy plugin IDs. Empty settings preserve
  today's hybrid RRF behavior. Invalid or unavailable selections fail clearly; there
  is no silent switch to another strategy.
- Request-scoped services rebind to the caller's owner-scoped `MemoryService` before
  retrieval or mutation. Plugins never receive an unscoped repository implicitly.
- Candidate count, graph depth, query bytes, context bytes, embedding dimensions and
  plugin execution time remain bounded at the host boundary.
- Recall traces retain strategy IDs, candidate ranks, fusion/reranker contributions,
  source IDs, owner/scope and errors without recording secrets or raw sensitive content.

## 4. Safe implementation stages

1. **Baseline and plan (this document):** inspect record taxonomy, service callers,
   `MemoryRepository` implementations, Surreal schema, plugin composition, API and
   cognition wiring. Preserve existing IDs and contracts.
2. **Strategy registry (source implemented, verification pending):** make rerankers
   real lifecycle contributions under one memory-owned registry; wire the existing
   `TrustReranker` through the active retrieval plugin. Default remains no reranker,
   preserving current ranking. The built-in family now publishes the registry, trust
   contribution, and configurable retrieval plugin. `reranker` accepts `none` or a
   stable `phoenix.memory.reranker.*` ID. Selected contributions resolve lazily at
   retrieval time, so a missing/inactive configured contribution reports an explicit
   unavailable error rather than changing behavior silently.
   Candidate generation now propagates configured embedder, lexical-index and vector
   repository errors instead of converting them to empty candidate lists. Recall trace
   and reinforcement remain best-effort after a successful recall, but failures are
   logged rather than discarded; this avoids hiding diagnostics failure while also
   avoiding turning a successful answer into a failed retrieval.
3. **Retrieval contracts:** add separately testable candidate-source and fusion
   interfaces, then adapt the current lexical/vector/native-RRF implementation. Keep
   `HybridRetriever::retrieve` and API response shapes as compatibility facades.
4. **Caller migration:** route agent context, memory API, CLI and scheduled cognition
   through host-resolved plugin services. Keep direct constructors only when no plugin
   inventory exists; a composed-but-unavailable plugin returns an explicit error.
   Cognition startup now composes `phoenix.memory.cognition` plus operation-focused
   context, capture, dream, working-memory, search, graph, prospective-cue, blackboard,
   handoff, profile, metamemory, affect, bandit, HippoRAG, communities, hierarchy,
   reflection, forgetting, procedural-skill, memory-OS, causality, Zettelkasten,
   compression, portable import/export, memory-tool, and theory-of-mind services. These adapters depend
   on the cognition root and reuse the same `CognitionService` clone/state. CLI exec and
   server composition register the family together; the existing root service remains
   available to current consumers. `AgentRunner` resolves those typed services and uses
   them for context assembly, turn capture, and scheduled dream maintenance; it binds
   them to the same model-enabled and owner-scoped service view as the root facade.
5. **Cognition integration:** register the cognition service and its subsystem
   contributions against the selected SurrealDB handle; ensure no second base record
   or run-history authority is introduced.
6. **Durable schema and migration:** add only fields/tables required by implemented
   strategies. Version and validate schema changes, preserve old kinds/records, provide
   backup/restore and a resumable backfill before any canonical projection changes.
7. **Inventory and operations:** expose active strategy IDs, settings (redacted),
   dependencies, health, source coverage and backend capability in API/CLI diagnostics.

## 5. Verification plan

When verification is authorized, run in this order: memory unit tests for each
strategy and registry lifecycle; SQLite repository contract tests; SurrealDB in-memory
schema/repository tests; persistent SurrealKV restart and backup/restore checks; API
route tests for owner isolation and unchanged payloads; agent-turn recall/capture tests;
frontend relay tests and a Windows local smoke run. Test every configured strategy's
missing dependency, explicit disable, storage error, timeout, owner mismatch and
shutdown path. Compare retrieval result IDs/ranks with the legacy default before
changing any default. Never report a strategy as implemented from registration alone.

## 6. Current limits and release gates

The current source now has feature folders in `phoenix-memory` and `phoenix-cognition`,
with original Rust module paths preserved, and lifecycle-managed capability adapters
for cognition context, turn capture, dream maintenance, working memory, tool search,
graph and retrieval algorithms, coordination, profiles, agent state, maintenance,
memory-OS coordination, causality, Zettelkasten, compression, portable import/export,
tool dispatch, and theory-of-mind collaborator models.
The current host has the first configurable strategy contribution boundary, not a
complete strategy marketplace. Candidate
retrieval and fusion are not yet independently contributed strategies; several routes
and agent paths instantiate specialist services directly; and the full SurrealDB runtime has not passed route-by-route, persistent
restart, frontend E2E or restore verification. The current user-requested stage is
source implementation without build, compile or test execution, so no new behavior in
this stage is claimed verified.
