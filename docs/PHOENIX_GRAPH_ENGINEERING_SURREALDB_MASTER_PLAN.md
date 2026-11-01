# Phoenix Graph Engineering + SurrealDB: Advanced Implementation Plan
**Document Version:** 2.0.0 (Master Engineering Blueprint)  
**Target:** Phoenix Universal Autonomous Agent Platform  
**Implementation Stack:** Rust Control Plane, SurrealDB 3.x Multi-Model Engine, Tauri 2 Shell, React + Vite UI, WASM/Native Plugin Architecture.

---

## 1. Executive Vision & Architectural Tenets

Phoenix is engineered as a **graph-native autonomous agent platform**, fundamentally transcending traditional GraphRAG applications or simple database graph visualizers. The platform couples SurrealDB's multi-model persistence (durable documents, native graph edges, HNSW/DiskANN vector indexes, and changefeeds) with an in-process, high-performance Rust compute layer (`petgraph`, SIMD vector math, Rayon).

```
┌────────────────────────────────────────────────────────────────────────┐
│                        PHOENIX DESKTOP (Tauri 2)                       │
│      React + Vite: Graph Explorer | Workflow Canvas | Proactive Inbox  │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ Local Authenticated IPC / WebSocket
┌───────────────────────────────────▼────────────────────────────────────┐
│                       PHOENIX RUST CONTROL PLANE                       │
│       Axum API | Event Bus | Mandates & Policies | Plugin Host         │
└───────────────────┬────────────────────────────────┬───────────────────┘
                    │                                │
┌───────────────────▼──────────────┐   ┌─────────────▼───────────────────┐
│       GRAPH PLATFORM CORE        │   │       AGENT PLATFORM RUNTIME    │
│  - 4-Graph Unified Ontology      │   │  - Autonomous Chief of Staff    │
│  - Graph Ingestion & Resolution  │   │  - Worker Swarms & Allocation   │
│  - Graph Compute Engine (Rust)   │   │  - Tool / MCP / A2A Connectors  │
│  - Staged GraphRAG & Provenance  │   │  - Durable Workflow DAG Engine  │
│  - Proactive Changefeed Monitor  │   │  - Human Attention & Approvals  │
└───────────────────┬──────────────┘   └─────────────┬───────────────────┘
                    │                                │
┌───────────────────▼────────────────────────────────▼───────────────────┐
│                    PHOENIX STORAGE GATEWAY (RUST)                      │
│      SurrealDB 3.x Adapter | Typed Repositories | Changefeed Consumer  │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │
┌───────────────────────────────────▼────────────────────────────────────┐
│                    SURREALDB MULTI-MODEL DATABASE                      │
│   Native Graph Edges | Documents | HNSW Vectors | Full-Text BM25       │
│   Changefeeds | Live Queries | ACID Transactions | Namespaces          │
└────────────────────────────────────────────────────────────────────────┘
```

### Core Architectural Principles
1. **Separation of Persistence and Computation**: SurrealDB acts as the durable multi-model ground truth; in-memory Rust engines compute graph topologies, paths, and centralities over bounded projections without exhausting desktop RAM.
2. **Four Distinct, Interconnected Graph Domains**: Strict separation between *Knowledge*, *Execution*, *Events*, and *Capabilities*, preventing conceptual pollution while enabling multi-graph cross-attention.
3. **Structured Ingestion with Strict Provenance**: No LLM writes directly to the graph without structured schema validation, entity resolution, and cryptographic source evidence linking.
4. **Staged Hybrid GraphRAG**: Multi-hop reasoning combining BM25 full-text search, vector embeddings, bounded neighborhood expansion, contradiction detection, and citation generation.
5. **Durable Graph Workflows**: Plans are executable DAGs with write-ahead state transitions, heartbeat leases, checkpoints, and crash-resilient replay.
6. **Proactive Changefeed Intelligence**: Real-time reaction to graph updates via SurrealDB changefeeds, evaluating team rules and mandates to propose actions without continuous LLM polling.

---

## 2. The Four Interconnected Graph Domains

```mermaid
graph TD
    subgraph KnowledgeGraph["1. Knowledge Graph (What Phoenix Knows)"]
        Entity[Entity / Person / Org / Code]
        Claim[Claim / Fact]
        Source[Source Document / Chunk]
        Source -->|mentions| Entity
        Claim -->|supports / contradicts| Entity
        Source -->|evidence_for| Claim
    end

    subgraph ExecutionGraph["2. Execution Graph (What Phoenix Is Doing)"]
        Goal[Strategic Goal]
        Plan[Plan DAG]
        Task[Task / Milestone]
        Agent[Agent Run / Swarm]
        Goal -->|decomposes_into| Plan
        Plan -->|contains| Task
        Task -->|assigned_to| Agent
        Task -->|depends_on| Task
    end

    subgraph EventGraph["3. Event Graph (What Changed & Why)"]
        Event[Source Event / Changefeed]
        Trigger[Trigger Envelope]
        Action[Autonomous Action / Ticket]
        Event -->|caused| Trigger
        Trigger -->|evaluated_by| Action
    end

    subgraph CapabilityGraph["4. Capability Graph (What Phoenix Can Do)"]
        Plugin[Plugin Manifest]
        Capability[Declared Capability]
        Tool[Tool / MCP Provider]
        Plugin -->|provides| Capability
        Capability -->|requires| Tool
    end

    %% Cross-Domain Relationships
    Action -->|spawns| Goal
    Agent -->|invokes| Capability
    Agent -->|reads / writes| Entity
    Event -->|invalidates| Claim
```

### 2.1 Domain 1: Knowledge Graph (`KG`)
- **Node Types**: `Entity`, `Person`, `Organization`, `Project`, `Concept`, `Topic`, `Document`, `DocumentChunk`, `Fact`, `Claim`, `Source`, `Location`, `Repository`, `CodeSymbol`.
- **Typed Edge Tables**:
  - `mentions` (`DocumentChunk` $\to$ `Entity`): includes `confidence`, `extraction_run_id`, `evidence_ref`.
  - `supports` (`Evidence` $\to$ `Claim`): includes `source_id`, `quote_hash`, `confidence`.
  - `contradicts` (`Evidence` | `Claim` $\to$ `Claim`): includes `divergence_score`, `detected_at`.
  - `part_of` (`Entity` $\to$ `Entity`): hierarchical containment.
  - `related_to` (`Entity` $\to$ `Entity`): associative semantic link.
  - `supersedes` (`Fact` $\to$ `Fact`): temporal deprecation.
- **Invariants**:
  - Every extracted claim points to a verifiable text chunk hash.
  - Competing claims are preserved in parallel with explicit `contradicts` relations; facts are never silently overwritten.
  - Temporal validity tracked via `valid_from` and `valid_until`.

### 2.2 Domain 2: Execution Graph (`EG`)
- **Node Types**: `Goal`, `Plan`, `Task`, `Subtask`, `AgentRun`, `ToolInvocation`, `PluginInvocation`, `Approval`, `Checkpoint`, `Artifact`, `Report`.
- **Typed Edge Tables**:
  - `decomposes_into` (`Goal` $\to$ `Task`): hierarchical decomposition.
  - `depends_on` (`Task` $\to$ `Task`): acyclic execution order dependency with `is_strict` and `condition`.
  - `assigned_to` (`Task` $\to$ `AgentRun`): operational assignment.
  - `invokes` (`AgentRun` $\to$ `ToolInvocation` | `PluginInvocation`): execution trace.
  - `produces` (`Task` | `AgentRun` $\to$ `Artifact` | `Report`): output linkage.
  - `blocked_by` (`Task` $\to$ `Approval` | `Task`): scheduling block.
- **Invariants**:
  - Fully idempotent task transitions with write-ahead logging in SurrealDB.
  - Acyclic validation enforced via in-process Tarjan DFS before execution.

### 2.3 Domain 3: Event Graph (`EvG`)
- **Node Types**: `Event`, `Observation`, `Alert`, `RuleEvaluation`, `Trigger`, `Incident`, `ActionOutcome`.
- **Typed Edge Tables**:
  - `caused` (`Event` $\to$ `Trigger`): causal origin.
  - `evaluated_by` (`Trigger` $\to$ `RuleEvaluation`): policy path trace.
  - `resulted_in` (`RuleEvaluation` $\to$ `Task` | `ActionOutcome`): autonomous action dispatch.
  - `correlated_with` (`Event` $\to$ `Event`): semantic grouping across multi-source events.
- **Invariants**:
  - Every event carries a SHA-256 idempotency hash, tenant/workspace scope, and timestamp.

### 2.4 Domain 4: Capability Graph (`CG`)
- **Node Types**: `Plugin`, `Capability`, `Tool`, `AgentProfile`, `Model`, `Provider`, `Skill`, `PermissionScope`.
- **Typed Edge Tables**:
  - `provides` (`Plugin` $\to$ `Capability`): declared capability offering.
  - `requires` (`Capability` $\to$ `PermissionScope` | `Tool`): security and dependency requirements.
  - `compatible_with` (`Plugin` $\to$ `Plugin`): compatibility matrices.
  - `conflicts_with` (`Plugin` $\to$ `Plugin`): mutual exclusivity declarations.
- **Invariants**:
  - Planners query the Capability Graph to synthesize dynamic plans matching available agent skills and permissions.

---

## 3. SurrealDB 3.x Schema & Multi-Model Mapping

```sql
-- ============================================================================
-- 1. TENANCY & WORKSPACE BOUNDARIES
-- ============================================================================
DEFINE TABLE workspace SCHEMAFULL;
DEFINE FIELD name ON workspace TYPE string;
DEFINE FIELD created_at ON workspace TYPE datetime VALUE time::now();
DEFINE FIELD settings ON workspace TYPE object FLEXIBLE;

-- ============================================================================
-- 2. KNOWLEDGE GRAPH SCHEMA
-- ============================================================================
DEFINE TABLE graph_entity SCHEMAFULL;
DEFINE FIELD workspace_id ON graph_entity TYPE record<workspace>;
DEFINE FIELD canonical_id ON graph_entity TYPE string;
DEFINE FIELD name ON graph_entity TYPE string;
DEFINE FIELD entity_type ON graph_entity TYPE string; -- 'Person', 'Org', 'Concept', 'Repo', etc.
DEFINE FIELD description ON graph_entity TYPE option<string>;
DEFINE FIELD properties ON graph_entity TYPE object FLEXIBLE;
DEFINE FIELD created_at ON graph_entity TYPE datetime VALUE time::now();
DEFINE INDEX idx_entity_canonical ON graph_entity FIELDS workspace_id, canonical_id UNIQUE;
DEFINE INDEX idx_entity_name_ft ON graph_entity FIELDS name SEARCH ANALYZER standard BM25;

DEFINE TABLE graph_chunk SCHEMAFULL;
DEFINE FIELD workspace_id ON graph_chunk TYPE record<workspace>;
DEFINE FIELD document_id ON graph_chunk TYPE string;
DEFINE FIELD content ON graph_chunk TYPE string;
DEFINE FIELD content_hash ON graph_chunk TYPE string;
DEFINE FIELD embedding ON graph_chunk TYPE option<array<float>>;
DEFINE INDEX idx_chunk_hash ON graph_chunk FIELDS workspace_id, content_hash UNIQUE;
DEFINE INDEX idx_chunk_ft ON graph_chunk FIELDS content SEARCH ANALYZER standard BM25;
-- HNSW Vector Index for semantic retrieval
DEFINE INDEX idx_chunk_vec ON graph_chunk FIELDS embedding HNSW DIMENSION 1536 DIST COSINE;

-- Typed Relation Tables
DEFINE TABLE mentions SCHEMAFULL TYPE RELATION IN graph_chunk OUT graph_entity;
DEFINE FIELD confidence ON mentions TYPE float;
DEFINE FIELD extraction_run ON mentions TYPE option<string>;

DEFINE TABLE graph_claim SCHEMAFULL;
DEFINE FIELD workspace_id ON graph_claim TYPE record<workspace>;
DEFINE FIELD subject_id ON graph_claim TYPE record<graph_entity>;
DEFINE FIELD predicate ON graph_claim TYPE string;
DEFINE FIELD object_value ON graph_claim TYPE string;
DEFINE FIELD confidence ON graph_claim TYPE float;
DEFINE FIELD status ON graph_claim TYPE string; -- 'unverified', 'verified', 'contradicted', 'retracted'
DEFINE FIELD valid_from ON graph_claim TYPE option<datetime>;
DEFINE FIELD valid_until ON graph_claim TYPE option<datetime>;
DEFINE FIELD created_at ON graph_claim TYPE datetime VALUE time::now();

DEFINE TABLE supports SCHEMAFULL TYPE RELATION IN graph_chunk OUT graph_claim;
DEFINE FIELD quote_excerpt ON supports TYPE string;
DEFINE FIELD created_at ON supports TYPE datetime VALUE time::now();

DEFINE TABLE contradicts SCHEMAFULL TYPE RELATION IN graph_claim OUT graph_claim;
DEFINE FIELD divergence_reason ON contradicts TYPE string;
DEFINE FIELD detected_at ON contradicts TYPE datetime VALUE time::now();

-- ============================================================================
-- 3. EXECUTION GRAPH SCHEMA
-- ============================================================================
DEFINE TABLE task SCHEMAFULL;
DEFINE FIELD workspace_id ON task TYPE record<workspace>;
DEFINE FIELD title ON task TYPE string;
DEFINE FIELD capability ON task TYPE string;
DEFINE FIELD status ON task TYPE string; -- 'pending', 'ready', 'running', 'completed', 'failed', 'blocked'
DEFINE FIELD retry_count ON task TYPE int DEFAULT 0;
DEFINE FIELD max_retries ON task TYPE int DEFAULT 3;
DEFINE FIELD checkpoint ON task TYPE option<object> FLEXIBLE;
DEFINE FIELD idempotency_key ON task TYPE string;
DEFINE FIELD created_at ON task TYPE datetime VALUE time::now();
DEFINE FIELD updated_at ON task TYPE datetime VALUE time::now();
DEFINE INDEX idx_task_idempotency ON task FIELDS workspace_id, idempotency_key UNIQUE;

DEFINE TABLE depends_on SCHEMAFULL TYPE RELATION IN task OUT task;
DEFINE FIELD is_strict ON depends_on TYPE bool DEFAULT true;
DEFINE FIELD created_at ON depends_on TYPE datetime VALUE time::now();

-- ============================================================================
-- 4. REALTIME CHANGEFEED & PROACTIVE WATCHER
-- ============================================================================
DEFINE TABLE graph_changefeed_checkpoint SCHEMAFULL;
DEFINE FIELD consumer_id ON graph_changefeed_checkpoint TYPE string;
DEFINE FIELD last_seq ON graph_changefeed_checkpoint TYPE int;
DEFINE FIELD updated_at ON graph_changefeed_checkpoint TYPE datetime VALUE time::now();
```

---

## 4. Graph Ingestion & Entity Resolution Pipeline

```
[ Raw Artifact / Document / Web Page / Repo ]
                     │
                     ▼ (SHA-256 Content Hash Verification)
[ Chunking & Normalization (Structure-Aware / AST Parser) ]
                     │
                     ▼ (LLM Structured Schema Extraction)
[ Raw Entities & Relationships Candidates ]
                     │
                     ▼
┌────────────────────────────────────────────────────────┐
│             DETERMINISTIC & SEMANTIC GATE              │
│  1. URI / UUID / Symbol Exact Matching                 │
│  2. Ontology Validation (Verify allowed predicates)    │
│  3. Jaro-Winkler / Levenshtein Alias Fuzzy Resolution  │
│  4. Cosine Similarity Vector Verification (> 0.88)     │
└────────────────────┬───────────────────────────────────┘
                     │
                     ▼
┌────────────────────────────────────────────────────────┐
│             TRANSACTIONAL PROVENANCE WRITE             │
│  - Upsert Canonical Entity (or alias cluster)          │
│  - Create 'mentions' and 'supports' edges with hashes  │
│  - Check for existing conflicting claims               │
│  - Emit 'contradicts' relation if disagreement found   │
└────────────────────────────────────────────────────────┘
```

### Advanced Entity Resolution Algorithm
1. **Deterministic Fast Path**: Exact match on canonical keys (`symbol_path`, `email`, `url`, `git_commit`, `doi`).
2. **Fuzzy Surface Path**: Lexical matching on entity titles using Jaro-Winkler ($\text{score} \ge 0.92$).
3. **Semantic Embedding Verification**: Check embedding cosine similarity against candidate cluster centroid ($\cos \theta \ge 0.88$).
4. **Disambiguation / Review Queue**: If $0.75 \le \text{similarity} < 0.88$, create a provisional node and enqueue an attention ticket for human confirmation or agent cross-examination.

---

## 5. In-Memory Graph Compute Engine (`petgraph` + Rust)

SurrealDB serves as the durable store, but compute-intensive graph operations are executed in-process using bounded Rust graph projections.

### Graph Analytics Capabilities
| Capability | Algorithm | Execution Strategy | Phoenix Use Case |
|---|---|---|---|
| **Cycle Detection** | Tarjan's Strongly Connected Components / DFS | In-process bounded DAG | Workflow and plan validation before execution |
| **Topological Sort** | Kahn's Algorithm / Reverse Post-Order | In-process DAG | Parallel execution scheduling of ready tasks |
| **Shortest / Weighted Path** | Dijkstra / A* with heuristic weights | In-memory `petgraph` projection | Finding minimum-hop connection between two entities |
| **Centrality Analysis** | PageRank & Betweenness Centrality | Rayon-parallelized vector math | Identifying critical architectural bottlenecks |
| **Community Detection** | Louvain / Leiden Modularity Clustering | Partitioned subgraph projections | Topic clustering and agent team assignment |
| **Impact Propagation** | Transitive Closure over `depends_on` | Forward BFS traversal | Git commit change impact analysis across files/tests |
| **Critical Path Method (CPM)** | Longest Path on DAG | Topological forward/backward pass | Project schedule and deadline estimation |

### Bounded Projection Loader Invariant
```rust
pub struct SubgraphBudget {
    pub max_nodes: usize,        // e.g., 5,000 nodes max in memory
    pub max_depth: u8,           // e.g., max 4 hops
    pub timeout_ms: u64,         // e.g., 5,000ms ceiling
    pub allowed_edge_types: Vec<String>,
}
```
Queries never execute unbounded database traversals. Subgraph projections enforce strict depth, count, and memory quotas.

---

## 6. Staged Hybrid GraphRAG Pipeline

```
                     User Query
                         │
                         ▼
┌────────────────────────────────────────────────────────┐
│  STAGE 1: Query Decomposition & Seed Entity Extraction │
│  - Extract explicit entities, keywords, and predicates │
│  - Identify temporal and tenant constraints            │
└────────────────────────┬───────────────────────────────┘
                         │
                         ▼
┌────────────────────────────────────────────────────────┐
│  STAGE 2: Multi-Signal Seed Retrieval (Candidate Pool) │
│  - Lexical BM25 Search on graph_entity & chunk         │
│  - HNSW Vector Cosine Search on embeddings             │
│  - Reciprocal Rank Fusion (RRF) to merge candidate seeds│
└────────────────────────┬───────────────────────────────┘
                         │
                         ▼
┌────────────────────────────────────────────────────────┐
│  STAGE 3: Bounded Neighborhood Expansion               │
│  - Expand 1 to 2 hops along high-confidence edges      │
│  - Traverse typed edges: mentions, supports, depends_on│
│  - Prune low-confidence and unverified relationships   │
└────────────────────────┬───────────────────────────────┘
                         │
                         ▼
┌────────────────────────────────────────────────────────┐
│  STAGE 4: Multi-Dimensional Evidence Reranking         │
│  Score = 0.35 * VectorSim + 0.25 * BM25 + 0.20 * GraphRel│
│        + 0.10 * SourceTrust + 0.10 * Recency           │
│        - ContradictionPenalty - RedundancyPenalty      │
└────────────────────────┬───────────────────────────────┘
                         │
                         ▼
┌────────────────────────────────────────────────────────┐
│  STAGE 5: LLM Synthesis with Verifiable Citations      │
│  - Format compact evidence subgraph into context       │
│  - Enforce explicit inline citations [Source:ChunkHash]│
│  - Run post-synthesis contradiction verification check │
└────────────────────────────────────────────────────────┘
```

---

## 7. Durable Workflow DAG Engine

The workflow engine executes complex multi-step plans as durable directed graphs.

### Execution Guarantees
1. **Write-Ahead State Transitions**: Every status change (`Pending` $\to$ `Ready` $\to$ `Running` $\to$ `Completed` | `Failed`) is committed to SurrealDB before triggering external side effects.
2. **Worker Leases & Heartbeats**: Workers acquire a lease on tasks with a 30-second TTL. If a worker process dies or stalls, the watchdog supervisor reclaims the task and reassigns it.
3. **Idempotency Keys**: Every task invocation derives a unique idempotency key from its inputs and parent task hash, preventing duplicate actions across retries.
4. **Crash Recovery**: On application reboot, the coordinator scans for in-flight tasks, recovers checkpoints from the database, and resumes execution seamlessly.

---

## 8. Proactive Changefeed Intelligence

The proactive engine consumes SurrealDB changefeeds and external triggers to identify opportunities and risks autonomously.

```mermaid
sequenceDiagram
    participant DB as SurrealDB (Changefeed)
    participant CF as Changefeed Consumer
    participant Rule as Evaluation Engine
    participant KG as Knowledge Graph
    participant Mandate as Mandate Manager
    participant Inbox as Proactive Inbox / Human

    DB->>CF: Stream row mutation (e.g. Doc updated / Claim contradicted)
    CF->>CF: Verify deduplication & sequence checkpoint
    CF->>Rule: Evaluate against proactive trigger rules
    Rule->>KG: Query affected 2-hop neighborhood
    Rule->>Mandate: Check autonomy budget & permissions
    alt Within Auto-Execution Mandate
        Mandate->>DB: Spawn background investigation Ticket
    else Requires Human Attention
        Mandate->>Inbox: Surface Attention Card with structured options
    end
```

### Proactive Trigger Scenarios
- **Contradiction Alert**: A newly ingested document introduces a claim contradicting an existing verified claim $\to$ surfaces a review ticket.
- **Workflow Dependency Unblocked**: Upstream task completes $\to$ downstream dependent tasks automatically transition to `Ready` and acquire worker slots.
- **Source Drift**: A tracked repository or web URL changes its content hash $\to$ schedules an incremental re-ingestion job.
- **Deadline Threat**: CPM calculation indicates a task delay pushes the project past its deadline $\to$ alerts the human operator.

---

## 9. Comprehensive Rust Modular Architecture

```
crates/
├── phoenix-graph-core/             # Canonical IDs, ontology registry, node/edge contracts
├── phoenix-graph-compute/          # petgraph algorithms, cycle detection, PageRank, CPM
├── phoenix-graph-ingest/           # Connectors, chunkers, AST parsers, entity extraction
├── phoenix-graph-resolution/       # Jaro-Winkler, Levenshtein, semantic embedding resolver
├── phoenix-graph-retrieval/        # Hybrid RRF, bounded neighborhood expansion, reranker
├── phoenix-graph-provenance/       # Cryptographic hashes, source evidence linking, citations
├── phoenix-storage-surrealdb/      # SurrealDB 3.x multi-model adapter & changefeed client
└── phoenix-superagent/             # Proactive Chief of Staff, slot management, worktrees
```

---

## 10. Phased Implementation Roadmap

```mermaid
gantt
    title Phoenix Graph Engineering Implementation Roadmap
    dateFormat  YYYY-MM-DD
    section Phase 1: Storage & Schemas
    SurrealDB 3.x Schemafull Migrations     :p1_1, 2026-11-02, 3d
    Typed Repository Adapters              :p1_2, after p1_1, 3d
    section Phase 2: Graph Core & Compute
    Ontology Registry & Validation         :p2_1, after p1_2, 3d
    petgraph Integration & Algorithms      :p2_2, after p2_1, 4d
    section Phase 3: Ingestion & Resolution
    Chunking & Content Hash Engine         :p3_1, after p2_2, 3d
    Entity Resolution & Provenance Store   :p3_2, after p3_1, 4d
    section Phase 4: Hybrid GraphRAG
    BM25 + HNSW Hybrid Search (RRF)        :p4_1, after p3_2, 3d
    Bounded Traversal & Evidence Reranking :p4_2, after p4_1, 4d
    section Phase 5: Workflow & Proactive
    Durable DAG Orchestrator               :p5_1, after p4_2, 4d
    SurrealDB Changefeed Proactive Worker  :p5_2, after p5_1, 4d
    section Phase 6: UI & Verification
    Tauri Graph Explorer & Workflow Canvas :p6_1, after p5_2, 5d
    End-to-End Stress & Regression Suite   :p6_2, after p6_1, 4d
```

### Detailed Phase Milestones

#### Phase 1: Storage & Schemas
- Apply complete SurrealQL schema definitions for `graph_entity`, `graph_chunk`, `graph_claim`, `task`, and typed relation tables (`mentions`, `supports`, `contradicts`, `depends_on`).
- Implement connection pooling, transaction wrappers, and schema migration runners.

#### Phase 2: Graph Core & In-Process Compute
- Build `phoenix-graph-core` with typed models, canonical IDs, and validation logic.
- Integrate `petgraph` in `phoenix-graph-compute` to implement Tarjan's cycle detection, topological sort, shortest paths, PageRank, and Critical Path Method (CPM).
- Enforce strict `SubgraphBudget` bounding to protect desktop memory.

#### Phase 3: Ingestion, Extraction & Entity Resolution
- Develop document ingestion pipelines with SHA-256 chunk hashing.
- Implement structured LLM extraction for entities, facts, and claims.
- Build multi-tier entity resolution: Exact $\to$ Fuzzy (Jaro-Winkler) $\to$ Semantic Cosine Similarity.
- Add contradiction detection on incoming claims against stored facts.

#### Phase 4: Staged Hybrid GraphRAG
- Implement lexical BM25 + HNSW vector hybrid retrieval with Reciprocal Rank Fusion (RRF).
- Implement 1-to-2 hop bounded neighborhood expansion along typed edges.
- Build a multi-signal evidence reranker taking into account lexical, vector, graph distance, source trust, and recency scores.
- Format structured evidence contexts with mandatory citation hashes.

#### Phase 5: Durable Workflow DAG & Proactive Changefeed
- Implement the durable workflow orchestrator executing multi-agent DAGs with write-ahead logging and worker heartbeats.
- Build the proactive changefeed consumer streaming mutations from SurrealDB.
- Connect rules and mandates to trigger autonomous actions or attention cards.

#### Phase 6: UI Visualization & Verification
- Deliver the React + Vite frontend panels (Interactive Graph Explorer, Workflow Canvas, Proactive Inbox).
- Implement comprehensive integration and stress test suites covering 10,000+ nodes, crash recovery, and cycle prevention.
