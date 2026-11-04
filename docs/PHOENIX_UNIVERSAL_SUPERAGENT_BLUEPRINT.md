# Phoenix Universal Super-Agent: Hyper-Modular Plugin Architecture & Master Implementation Blueprint
**Rust-First, Graph-Engineered, Proactive, SurrealDB-Backed Autonomous Agent Platform**

- **Document Version:** 3.0.0 (Master Engineering Blueprint)
- **Target Platform:** Phoenix Platform (`crates/plugins/proactive/phoenix-superagent`, `crates/kernel/phoenix-plugin-sdk`, `crates/platform/storage/phoenix-storage-surrealdb`)
- **Desktop / Frontend:** Tauri 2 / React + Vite + TypeScript (Tailwind + Lucide + Shadcn)
- **State & Knowledge Substrate:** SurrealDB 3.x (Document + Graph RELATE + Vector / Full-Text + Live Queries)
- **Plugin Sandbox & Execution:** WASM / WASI (Wasmtime) + Isolated Native Processes (`bwrap`) + Remote MCP / A2A Services
- **Status:** Architectural Blueprint & Comprehensive Phased Engineering Plan

---

## 1. Executive Vision & Core Paradigm

Phoenix is a **Universal Autonomous Super-Agent Platform**, not an isolated coding assistant. Its engine understands persistent goals, monitors authorized event streams, evaluates whether proactive action is warranted, generates durable work tickets, dynamically schedules specialized agents, executes sandboxed capabilities via plugins, verifies real-world outcomes, and updates human operators under a strict **Attention-Conservation Contract**.

### The Core Architectural Tenet
> **"One trusted, minimal Rust control plane; durable execution graphs; bounded authority through immutable Mandates; and an ecosystem where EVERY SINGLE CAPABILITY is an independently installable, sandboxed plugin."**

### Foundational Invariants:
1. **Universal Multi-Domain Capabilities:** Software engineering is simply one capability family alongside Deep Web Research, Computer/Browser Use, Productivity & Office, Inter-Agent (A2A) Messaging, Data & Analytics, Business Operations, Personal Knowledge (Second Brain), and IoT/OS System Automation.
2. **Attention-Conservation Law:**
   - **Silent Execution:** Stays completely quiet while executing turns.
   - **Speaks only for Value & Decisions:** Communicates only when human authorization/input is strictly required or when a verified deliverable is produced.
   - **One Question at a Time:** Emits structured single questions with actionable choices rather than chat sprawl.
   - **Stops by Impact:** Drives work to verified milestones (tested PR, certified document, verified database update), never by arbitrary loop counters.
3. **Graph-Native Everything:** The system models Goals, Tickets, Triggers, Threads, Agents, Artifacts, and Memory not as loose flat tables, but as **four interconnected graphs** in SurrealDB (`Execution Graph`, `Knowledge Graph`, `Event Graph`, `Capability Graph`).
4. **Zero Untrusted Code in Core:** Core never loads dynamic libraries (`.so`/`.dll`) into its process space. All plugins run inside:
   - **WASM/WASI Sandboxes (Wasmtime):** Portable, memory-isolated, capability-restricted.
   - **Out-of-Process Native Containers:** Unprivileged Linux namespaces (`phoenix-bwrap`) or dedicated OS worker processes.
   - **Remote MCP / A2A Connectors:** Process-isolated standardized RPC adapters.

---

## 2. Global System Topology

```
+---------------------------------------------------------------------------------------+
|                               TAURI 2 DESKTOP APPLICATION                             |
|                           React + Vite + TypeScript + Tailwind                        |
|                                                                                       |
|  [Universal Chat]  [Autopilot]  [Task Board]  [Knowledge Graph]  [Attention Inbox]    |
+---------------------------------------------------------------------------------------+
                                           |  WebSocket / SSE (Live Queries)
                                           v
+---------------------------------------------------------------------------------------+
|                               PHOENIX CONTROL PLANE (Axum)                             |
|                                                                                       |
|   +-----------------------+   +----------------------+   +------------------------+   |
|   | Chief of Staff/Router |   | Model Gateway Router |   | Attention & Inbox Svc  |   |
|   +-----------------------+   +----------------------+   +------------------------+   |
|   | Deterministic Gate    |   | Mandate Issuer       |   | Audit & Telemetry      |   |
|   +-----------------------+   +----------------------+   +------------------------+   |
+---------------------------------------------------------------------------------------+
                                           |
                                           v
+---------------------------------------------------------------------------------------+
|                      PHOENIX PROACTIVE EXECUTION ENGINE (PPEE)                        |
|                                                                                       |
|   Event Ingestion ---> Trigger Normalizer ---> Thread Correlator ---> Subscriptions   |
|                                                       |                               |
|   Deterministic Gate ---> MasterAssessor (LLM) ---> Policy Decision                   |
|                                                       |                               |
|   Goal & Plan DAG Orchestrator <----------------------+                               |
|            |                                                                          |
|            +---> Concurrency Pool (N Background Slots + 1 Reserved Human Slot)        |
|            |                                                                          |
|            +---> Ticket Lifecycle (8-Tier Priority Stage Calculus)                    |
|            |                                                                          |
|            +---> Assignment Scheduler ---> Worker Sessions                            |
+---------------------------------------------------------------------------------------+
                                           |
                                           v
+---------------------------------------------------------------------------------------+
|                             ISOLATED PLUGIN RUNTIME FABRIC                            |
|                                                                                       |
|   +------------------------------------+   +--------------------------------------+   |
|   |  WASM/WASI Sandbox (Wasmtime)      |   |  Native Process Sandbox (bwrap)      |   |
|   |  - Web Research                    |   |  - Git Worktrees & Compiler Tools    |   |
|   |  - Document Extraction & PDF       |   |  - Shell & Local CLI Shims           |   |
|   |  - Data Transforms & Analytics     |   |  - Heavy Media Encoding              |   |
|   +------------------------------------+   +--------------------------------------+   |
|   |  Remote MCP Server Host / Client   |   |  A2A Inter-Agent Protocol Adapter    |   |
|   |  - GitHub, Slack, Linear, Notion   |   |  - Peer-to-Peer Agent Collaboration  |   |
|   +------------------------------------+   +--------------------------------------+   |
+---------------------------------------------------------------------------------------+
                                           |
                                           v
+---------------------------------------------------------------------------------------+
|                       SURREALDB 3.x PERSISTENCE & GRAPH SUBSTRATE                     |
|                                                                                       |
|   Tables: sources, triggers, threads, mandates, goals, tickets, assignments, outbox   |
|   Graphs: ->subscribes->, ->depends_on->, ->produces->, ->delegates_to->, ->follows->  |
|   Memory: Working + Episodic + Semantic (HNSW Vector) + Procedural + Graph Memory     |
|   Live Query Engine: Push real-time table mutations to UI over WebSockets             |
+---------------------------------------------------------------------------------------+
```

---

## 3. The Four Core Graphs

Rather than treating the graph as a visualization gimmick, Phoenix implements **four explicit, interconnected graphs** in SurrealDB:

```mermaid
graph TD
    subgraph ExecutionGraph [1. Execution Graph]
        G[Goal: Prepare Market Expansion]
        T1[Ticket 1: Deep Competitor Research]
        T2[Ticket 2: Financial Model Spreadsheet]
        T3[Ticket 3: Executive PDF Brief]
        A1[Assignment 1: Research Agent]
        A2[Assignment 2: Data Analyst Agent]
        Art1[Artifact: Evidence Dataset]
        Art2[Artifact: XLSX Model]

        G -->|CONTAINS| T1
        G -->|CONTAINS| T2
        G -->|CONTAINS| T3
        T1 -->|ASSIGNED_TO| A1
        T2 -->|ASSIGNED_TO| A2
        A1 -->|PRODUCES| Art1
        T2 -->|DEPENDS_ON| Art1
        A2 -->|PRODUCES| Art2
        T3 -->|DEPENDS_ON| Art2
    end

    subgraph EventGraph [2. Event Graph]
        Src[Source: GitHub Webhook]
        Trig[Trigger: Check Run Failure]
        Thrd[Thread: PR #104]
        Trig -->|INGESTED_FROM| Src
        Trig -->|BELONGS_TO| Thrd
        T1 -->|SUBSCRIBES_TO| Thrd
    end

    subgraph KnowledgeGraph [3. Knowledge Graph]
        Ent1[Entity: Company Alpha]
        Ent2[Entity: Product Beta]
        Claim[Claim: Lowered Price by 15%]
        Ent1 -->|OWNS| Ent2
        Claim -->|MENTIONS| Ent2
        Claim -->|EXTRACTED_FROM| Art1
    end

    subgraph CapabilityGraph [4. Capability Graph]
        Plg[Plugin: phoenix.research.web]
        Cap[Capability: web.search]
        Tool[Tool: duckduckgo_search]
        Plg -->|EXPOSES| Cap
        Cap -->|PROVIDES| Tool
        A1 -->|USES_CAPABILITY| Cap
    end
```

### Graph 1: The Execution Graph
- **Node Types:** `Goal`, `Plan`, `Ticket`, `Subtask`, `Assignment`, `AgentProfile`, `Artifact`, `Checkpoint`, `Approval`.
- **Edge Types:** `DEPENDS_ON`, `CONTAINS`, `ASSIGNED_TO`, `PRODUCES`, `VERIFIED_BY`, `BLOCKED_BY`, `SUPERSEDES`, `RETRIES`, `APPROVED_BY`.
- **Orchestration Capabilities:** Dynamic DAG execution, parallel branch execution, cycle and deadlock detection, critical path calculation, partial reruns, and failure compensation workflows.

### Graph 2: The Event Graph
- **Node Types:** `Source`, `Trigger`, `Thread`, `Actor`, `Correlation`.
- **Edge Types:** `PRODUCES`, `BELONGS_TO`, `CORRELATES_WITH`, `SUBSCRIBES_TO`, `FANS_OUT_TO`.
- **Orchestration Capabilities:** Multi-source correlation, thread grouping, cryptographic idempotency deduplication, and direct context fan-out.

### Graph 3: The Knowledge Graph (GraphRAG Memory)
- **Node Types:** `Entity`, `Claim`, `Document`, `Organization`, `Person`, `Topic`, `Location`.
- **Edge Types:** `WORKS_FOR`, `OWNS`, `CONTRADICTS`, `SUPPORTS`, `DERIVED_FROM`, `MENTIONS`, `PART_OF`.
- **Orchestration Capabilities:** Contradiction detection, multi-hop claim verification, source provenance tracking, and hybrid Vector + Graph retrieval.

### Graph 4: The Capability Graph
- **Node Types:** `Plugin`, `PluginVersion`, `Capability`, `Tool`, `PermissionScope`.
- **Edge Types:** `EXPOSES`, `PROVIDES`, `REQUIRES_PERMISSION`, `DEPENDS_ON_PLUGIN`.
- **Orchestration Capabilities:** Dynamic capability discovery by Router agents without hard-coded domain logic.

---

## 4. Hyper-Modular Plugin Model & Manifest Specification

Every capability in Phoenix is packaged as an isolated plugin with a strict, declarative manifest (`phoenix.plugin.yaml`).

### 4.1 Declarative Manifest Standard (`phoenix.plugin.yaml`)

```yaml
apiVersion: phoenix.dev/v1
kind: Plugin
metadata:
  id: phoenix.research.web
  name: "Deep Web Research & Fact Verification"
  version: 1.0.0
  description: "Search, crawl, extract, and multi-source verify web information."
  publisher: phoenix-community
  license: Apache-2.0

spec:
  category: research
  runtime:
    type: wasm # wasm | native_process | remote_mcp | a2a
    entrypoint: plugin.wasm
    timeout_seconds: 120
    memory_mb: 256

  capabilities:
    - id: web.search
      description: "Perform search queries with ranking and query expansion."
      input_schema: schemas/search.input.json
      output_schema: schemas/search.output.json
      risk: low
    - id: web.fetch
      description: "Retrieve web pages and extract clean markdown readability trees."
      input_schema: schemas/fetch.input.json
      output_schema: schemas/fetch.output.json
      risk: medium
    - id: web.verify_claims
      description: "Cross-examine claims across multiple independent sources."
      input_schema: schemas/verify.input.json
      output_schema: schemas/verify.output.json
      risk: low

  sources:
    - id: web.change_monitor
      description: "Monitors page diffs and RSS feeds."
      events:
        - page.content_changed
        - feed.entry_published

  channels:
    - id: web.webhook_alert
      description: "Emits verified alert payloads to configured external webhooks."

  permissions:
    network:
      mode: allowlist
      hosts: ["api.search.brave.com", "api.tavily.com", "html.duckduckgo.com"]
    filesystem:
      read: ["plugin-cache"]
      write: ["plugin-cache", "task-artifacts"]
    secrets:
      - BRAVE_SEARCH_API_KEY
      - TAVILY_API_KEY

  resources:
    max_concurrency: 4
    max_cpu_seconds: 60
    max_memory_mb: 256

  compatibility:
    phoenix_api: ">=1.0 <2.0"
    platforms: [windows, linux, macos]
```

### 4.2 Three-Tier Plugin Isolation Runtime
1. **WASM / WASI (Wasmtime):** Default for compute, text processing, search, data analysis, PDF generation, and document readers. Memory is capped, syscalls are sandboxed, and filesystem access is virtualized.
2. **Native Process Sandbox (`phoenix-bwrap` / Firejail):** For workloads requiring native compilers, heavy CLIs (`git`, `gh`, `docker`), or system commands. Executed in isolated unprivileged Linux user namespaces with read-only root and private `/tmp`.
3. **MCP & A2A Remote Adapters:** For external third-party services (GitHub, Slack, Linear, Notion, external agents) over STDIO or SSE, validated against JSON Schemas.

---

## 5. Phoenix Proactive Execution Engine (PPEE)

### 5.1 End-to-End Event Lifecycle

```mermaid
sequenceDiagram
    autonumber
    actor External as Event Source (GitHub / Feishu / Slack / Webhook / A2A)
    participant Bus as Event Bus & Deduplicator
    participant Gate as Deterministic Policy Gate
    participant Assessor as Semantic Assessor (LLM)
    participant MandateMgr as Mandate & Authority Manager
    participant GraphOrch as Execution Graph & DAG Orchestrator
    participant Pool as Slot Pool (N Workers + 1 Human Reserved)
    participant Worker as Sandboxed Worker Session (WASM/Process)
    participant Outbox as Reliable Outbox Queue
    actor Human as Human Attention Inbox

    External->>Bus: Ingest Raw Event Payload
    Bus->>Bus: Deduplicate by (source_id, event_hash) & Persist Trigger
    Bus->>Bus: Correlate with Thread, Goal, and Subscriptions

    alt Thread has active Subscriptions
        Bus->>Worker: Direct Fan-out Context (Bypasses Gate)
        Worker->>Worker: Continue task with new evidence
    else New Event Stream
        Bus->>Gate: Evaluate Deterministic Gate
        alt Fails gate (unauthorized/prohibited)
            Gate-->>Bus: Drop with Audit Reason (not_a_member, bot_ignored)
        else Allowed Member Mention (Explicit)
            Gate->>MandateMgr: Issue Mandate (Strength: Explicit)
        else Proactive Candidate (Inferred)
            Gate->>Assessor: Evaluate Rule Match (Slow Gate)
            alt Matches active policy rule
                Assessor->>MandateMgr: Issue Mandate (Strength: Inferred)
            else Observe Mode
                Assessor->>Bus: Record "Would Accept" (Audit Only)
            end
        end

        MandateMgr->>GraphOrch: Create Ticket & Bind Mandate
        GraphOrch->>GraphOrch: Build DAG & Dependency Nodes
        GraphOrch->>Pool: Request Concurrency Slot
        Pool->>Worker: Spawn Sandboxed Session (WASM/bwrap)

        par Execution & Supervision
            Worker->>Worker: Execute capabilities, tools, background jobs (>5s offload)
            alt Reaches Question / Blocker
                Worker->>Human: Post Structured Single Question Card
                Worker->>Pool: Release Worker Slot (AwaitingAnswer)
            else Reaches Completion
                Worker->>Outbox: Enqueue Deliverable Artifact / PR / Report
            end
        and Outbox Delivery
            Outbox->>External: Deliver via Channel with Exponential Backoff
        end
    end
```

### 5.2 Deterministic 8-Tier Priority Stage State Machine
Every ticket evaluates its stage strictly from top to bottom (first matching condition wins):
1. `DeliveryFailed`: Input delivery failed; retrying with exponential backoff ($2\text{s} \to 64\text{s}$).
2. `AwaitingAnswer`: Posed a structured `Attention` question to a human; paused, worker slot freed.
3. `AwaitingReview`: Worker reported `ready`; awaiting human review of deliverable; worker slot freed.
4. `Blocked`: Worker encountered an unresolvable external blocker; worker slot freed.
5. `Failed`: Execution encountered terminal error; worker slot freed.
6. `Queued`: Admitted and authorized; waiting for a concurrency slot in the worker pool.
7. `Idle`: Finished turn, reported `waiting` for incoming triggers on subscribed threads; slot freed.
8. `Working`: Active turn running tools/commands in sandbox; holds worker slot.

### 5.3 Concurrency & Background Supervision
- **$N + 1$ Concurrency Pool:** Proactive tasks run across $N$ worker slots (default 4). Exactly **1 slot is reserved exclusively for human wakeups**, ensuring interactive user requests are never queued behind background work.
- **5-Second Command Offload:** Commands running $>5\text{s}$ are automatically shifted into background jobs, freeing the turn loop to receive concurrent incoming context.
- **30-Minute Hard Timeout Reaper:** Watchdog terminates runaway processes exceeding 30 minutes, producing a structured timeout report.

---

## 6. Complete Universal Plugin Catalogue (12 Families)

The Phoenix capability ecosystem decomposes into **12 capability families**, each composed of modular, independently versioned plugins:

```
crates/plugins/
├── research/
│   ├── plugin-web-search/             # Brave, Tavily, DuckDuckGo search adapters
│   ├── plugin-deep-research/          # Question decomposition, multi-source claim verification
│   ├── plugin-website-reader/         # Readability DOM parser, link discovery, page diff monitor
│   ├── plugin-news-monitor/           # RSS/Atom reader, topic tracking, alert thresholds
│   └── plugin-academic-research/      # arXiv, Semantic Scholar, DOI citation graphs
├── browser/
│   ├── plugin-browser-session/        # Playwright / CDP headless browser session pool
│   ├── plugin-dom-interact/           # Accessibility tree navigation, click, form fill
│   └── plugin-visual-grounding/       # Screenshot capture, visual bounding box grounding
├── productivity/
│   ├── plugin-email-agent/            # IMAP/SMTP, Google Workspace, Outlook email triage & draft
│   ├── plugin-calendar-agent/         # CalDAV, Google Calendar, meeting brief generator
│   └── plugin-tasks-todos/            # Linear, Todoist, GitHub Issues task synchronization
├── communication/
│   ├── plugin-slack-adapter/          # Slack Bolt webhook receiver, block kit message builder
│   ├── plugin-discord-adapter/        # Discord bot gateway, thread listener, embeds
│   ├── plugin-feishu-adapter/         # Lark/Feishu events, interactive card elements
│   ├── plugin-telegram-adapter/       # Telegram bot API long-polling & webhook
│   └── plugin-a2a-protocol/           # Agent-to-Agent direct chat & task delegation
├── documents/
│   ├── plugin-pdf-engine/             # PDF text extraction, OCR (Tesseract), PDF report generator
│   ├── plugin-office-docx/            # Word document (.docx) reading, editing, and templating
│   ├── plugin-office-xlsx/            # Excel (.xlsx) data processing and formula validation
│   └── plugin-markdown-html/          # Markdown parser, KaTeX math renderer, HTML exporter
├── data-analytics/
│   ├── plugin-sql-connector/          # Read-only PostgreSQL, MySQL, SQLite query engine
│   ├── plugin-csv-analytics/          # Polars-backed high-speed data cleaning and statistics
│   └── plugin-chart-generator/        # SVG / Vega-Lite chart rendering (XY, bar, scatter)
├── media-creative/
│   ├── plugin-image-generation/       # Stable Diffusion, DALL-E, Flux API adapters
│   ├── plugin-audio-transcription/    # Local Whisper.cpp / OpenAI Whisper transcription
│   └── plugin-speech-synthesis/       # ElevenLabs, Edge TTS voice synthesis
├── business-ops/
│   ├── plugin-crm-connector/          # HubSpot, Salesforce, Bigin lead pipeline reader
│   └── plugin-invoice-extractor/      # Structured financial receipt & expense parser
├── coding-devops/
│   ├── plugin-git-worktrees/          # Git worktree lifecycle manager per ticket slug
│   ├── plugin-compiler-runner/        # Rust, Node, Python sandboxed test & build runner
│   ├── plugin-automerge-engine/       # Line diff threshold (<200), approval & CI check validator
│   └── plugin-security-scanner/       # Cargo-audit, Semgrep, Trivy vulnerability parser
├── system-device/
│   ├── plugin-fs-watcher/             # Notify-rs local filesystem directory change detector
│   ├── plugin-sys-diagnostics/        # Sysinfo CPU, RAM, disk, network health monitor
│   └── plugin-bwrap-sandbox/          # Linux unprivileged container sandbox manager
├── personal-knowledge/
│   ├── plugin-second-brain/           # Markdown note capture, bi-directional link indexer
│   └── plugin-graphrag-memory/        # SurrealDB HNSW vector + Knowledge graph retriever
└── interoperability/
    ├── plugin-mcp-client/             # Standard Model Context Protocol tool & resource client
    ├── plugin-mcp-server/             # Exposes Phoenix capabilities as an MCP server
    └── plugin-webhook-engine/         # Generic incoming/outgoing signed HMAC webhook runner
```

---

## 7. Master SurrealDB 3.x Schema Definition

```surrealql
-- ============================================================================
-- PHOENIX UNIVERSAL SUPER-AGENT SCHEMA (SurrealDB 3.x)
-- ============================================================================

-- 1. Identity & Workspaces
DEFINE TABLE IF NOT EXISTS workspace SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS name ON TABLE workspace TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE workspace TYPE datetime DEFAULT time::now();

-- 2. Plugins & Capabilities
DEFINE TABLE IF NOT EXISTS plugin SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS manifest_id ON TABLE plugin TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE plugin TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE plugin TYPE string;
DEFINE FIELD IF NOT EXISTS runtime_type ON TABLE plugin TYPE string; -- 'wasm', 'native', 'mcp', 'a2a'
DEFINE FIELD IF NOT EXISTS enabled ON TABLE plugin TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS permissions ON TABLE plugin TYPE object;
DEFINE FIELD IF NOT EXISTS manifest_yaml ON TABLE plugin TYPE string;
DEFINE INDEX IF NOT EXISTS idx_plugin_manifest ON TABLE plugin COLUMNS manifest_id UNIQUE;

DEFINE TABLE IF NOT EXISTS plugin_capability SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS plugin_id ON TABLE plugin_capability TYPE record<plugin>;
DEFINE FIELD IF NOT EXISTS capability_id ON TABLE plugin_capability TYPE string; -- e.g. 'web.search'
DEFINE FIELD IF NOT EXISTS risk_level ON TABLE plugin_capability TYPE string; -- 'low', 'medium', 'high', 'critical'
DEFINE FIELD IF NOT EXISTS input_schema ON TABLE plugin_capability TYPE object;
DEFINE FIELD IF NOT EXISTS output_schema ON TABLE plugin_capability TYPE object;
DEFINE INDEX IF NOT EXISTS idx_cap_id ON TABLE plugin_capability COLUMNS capability_id UNIQUE;

-- 3. Sources & Event Streams
DEFINE TABLE IF NOT EXISTS source SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS plugin_id ON TABLE source TYPE record<plugin>;
DEFINE FIELD IF NOT EXISTS kind ON TABLE source TYPE string; -- 'github', 'feishu', 'slack', 'fs_watch'
DEFINE FIELD IF NOT EXISTS name ON TABLE source TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE source TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS config ON TABLE source TYPE object;
DEFINE FIELD IF NOT EXISTS read_cursor ON TABLE source TYPE option<string>;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE source TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE source TYPE record<source>;
DEFINE FIELD IF NOT EXISTS external_id ON TABLE thread TYPE string; -- 'issue:104', 'chat:oc_987'
DEFINE FIELD IF NOT EXISTS title ON TABLE thread TYPE option<string>;
DEFINE FIELD IF NOT EXISTS last_event_at ON TABLE thread TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_thread_ext ON TABLE thread COLUMNS source_id, external_id UNIQUE;

DEFINE TABLE IF NOT EXISTS trigger SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE trigger TYPE record<thread>;
DEFINE FIELD IF NOT EXISTS external_event_id ON TABLE trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_id ON TABLE trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_name ON TABLE trigger TYPE string;
DEFINE FIELD IF NOT EXISTS is_bot ON TABLE trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS addresses_agent ON TABLE trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS payload ON TABLE trigger TYPE object;
DEFINE FIELD IF NOT EXISTS payload_hash ON TABLE trigger TYPE string;
DEFINE FIELD IF NOT EXISTS received_at ON TABLE trigger TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_trigger_dedup ON TABLE trigger COLUMNS thread_id, external_event_id UNIQUE;

-- 4. Policies & Mandates
DEFINE TABLE IF NOT EXISTS policy SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS version ON TABLE policy TYPE string;
DEFINE FIELD IF NOT EXISTS accept_mode ON TABLE policy TYPE string; -- 'off', 'observe', 'auto'
DEFINE FIELD IF NOT EXISTS admission_matrix ON TABLE policy TYPE object;
DEFINE FIELD IF NOT EXISTS rules ON TABLE policy TYPE array<object>;
DEFINE FIELD IF NOT EXISTS is_active ON TABLE policy TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE policy TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS mandate SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS principal ON TABLE mandate TYPE string;
DEFINE FIELD IF NOT EXISTS strength ON TABLE mandate TYPE string; -- 'explicit', 'inferred'
DEFINE FIELD IF NOT EXISTS authorized_capabilities ON TABLE mandate TYPE array<string>;
DEFINE FIELD IF NOT EXISTS resource_scope ON TABLE mandate TYPE object;
DEFINE FIELD IF NOT EXISTS max_duration_seconds ON TABLE mandate TYPE int DEFAULT 3600;
DEFINE FIELD IF NOT EXISTS policy_version ON TABLE mandate TYPE string;
DEFINE FIELD IF NOT EXISTS is_revoked ON TABLE mandate TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE mandate TYPE datetime DEFAULT time::now();

-- 5. Goals & Tickets (Execution Graph Nodes)
DEFINE TABLE IF NOT EXISTS goal SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS workspace_id ON TABLE goal TYPE record<workspace>;
DEFINE FIELD IF NOT EXISTS title ON TABLE goal TYPE string;
DEFINE FIELD IF NOT EXISTS desired_outcome ON TABLE goal TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE goal TYPE string; -- 'active', 'paused', 'completed', 'failed'
DEFINE FIELD IF NOT EXISTS plan_graph ON TABLE goal TYPE object;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS ticket SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS goal_id ON TABLE ticket TYPE option<record<goal>>;
DEFINE FIELD IF NOT EXISTS mandate_id ON TABLE ticket TYPE record<mandate>;
DEFINE FIELD IF NOT EXISTS short_slug ON TABLE ticket TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE ticket TYPE string;
DEFINE FIELD IF NOT EXISTS capability_family ON TABLE ticket TYPE string; -- 'coding', 'research', 'data', etc.
DEFINE FIELD IF NOT EXISTS stage ON TABLE ticket TYPE string; -- 8-tier priority stage
DEFINE FIELD IF NOT EXISTS work_directory ON TABLE ticket TYPE string;
DEFINE FIELD IF NOT EXISTS active_attention ON TABLE ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS ended_at ON TABLE ticket TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS end_reason ON TABLE ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE ticket TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE ticket TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_ticket_slug ON TABLE ticket COLUMNS short_slug UNIQUE;

DEFINE TABLE IF NOT EXISTS assignment SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE assignment TYPE record<ticket>;
DEFINE FIELD IF NOT EXISTS agent_profile ON TABLE assignment TYPE string;
DEFINE FIELD IF NOT EXISTS session_id ON TABLE assignment TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE assignment TYPE string; -- 'pending', 'running', 'ended'
DEFINE FIELD IF NOT EXISTS started_at ON TABLE assignment TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS completed_at ON TABLE assignment TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE assignment TYPE option<object>;

-- 6. Artifacts & Outbox
DEFINE TABLE IF NOT EXISTS artifact SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE artifact TYPE option<record<ticket>>;
DEFINE FIELD IF NOT EXISTS name ON TABLE artifact TYPE string;
DEFINE FIELD IF NOT EXISTS mime_type ON TABLE artifact TYPE string;
DEFINE FIELD IF NOT EXISTS size_bytes ON TABLE artifact TYPE int;
DEFINE FIELD IF NOT EXISTS sha256_hash ON TABLE artifact TYPE string;
DEFINE FIELD IF NOT EXISTS storage_uri ON TABLE artifact TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE artifact TYPE datetime DEFAULT time::now();

DEFINE TABLE IF NOT EXISTS outbox SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE outbox TYPE option<record<ticket>>;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE outbox TYPE record<source>;
DEFINE FIELD IF NOT EXISTS channel_address ON TABLE outbox TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE outbox TYPE object;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE outbox TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS next_attempt_at ON TABLE outbox TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS delivered_at ON TABLE outbox TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS receipt ON TABLE outbox TYPE option<object>;

-- 7. Graph Relations (SurrealDB RELATE Edges)
-- Ticket Subscribes to Thread
DEFINE TABLE IF NOT EXISTS subscribes SCHEMAFULL TYPE RELATION FROM ticket TO thread;
DEFINE FIELD IF NOT EXISTS context_only ON TABLE subscribes TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS subscribed_at ON TABLE subscribes TYPE datetime DEFAULT time::now();

-- Ticket Depends On Ticket (DAG Edge)
DEFINE TABLE IF NOT EXISTS depends_on SCHEMAFULL TYPE RELATION FROM ticket TO ticket;
DEFINE FIELD IF NOT EXISTS dependency_type ON TABLE depends_on TYPE string; -- 'strict', 'soft'

-- Ticket Produces Artifact
DEFINE TABLE IF NOT EXISTS produces SCHEMAFULL TYPE RELATION FROM ticket TO artifact;

-- Knowledge Graph Claim Mentions Entity
DEFINE TABLE IF NOT EXISTS mentions SCHEMAFULL TYPE RELATION;
DEFINE FIELD IF NOT EXISTS confidence ON TABLE mentions TYPE float DEFAULT 1.0;

-- Knowledge Claim Contradicts Claim
DEFINE TABLE IF NOT EXISTS contradicts SCHEMAFULL TYPE RELATION;
DEFINE FIELD IF NOT EXISTS reason ON TABLE contradicts TYPE string;
```

---

## 8. Master Phased Implementation Roadmap

```mermaid
gantt
    title Phoenix Universal Super-Agent Implementation Roadmap
    dateFormat  YYYY-MM-DD
    section Phase 1: Storage & Kernel
    SurrealDB 3.x Schema & Migrations       :p1_1, 2026-11-02, 5d
    Plugin Kernel v2 & Manifest Engine      :p1_2, after p1_1, 5d
    section Phase 2: Proactive Engine
    Multi-Source Ingest & Idempotency       :p2_1, after p1_2, 4d
    Gate, Admission Matrix & Mandates       :p2_2, after p2_1, 4d
    8-Tier Stage Machine & Slot Pools       :p2_3, after p2_2, 4d
    section Phase 3: Sandboxed Plugins
    WASM/WASI Wasmtime Host Engine          :p3_1, after p2_3, 6d
    Bubblewrap Container Sandbox            :p3_2, after p3_1, 4d
    section Phase 4: Capability Families
    Research & Browser Plugins              :p4_1, after p3_2, 6d
    Productivity & Documents Plugins        :p4_2, after p4_1, 5d
    Coding & DevOps Git Worktrees           :p4_3, after p4_2, 5d
    section Phase 5: Graph Orchestration
    Execution Graph & DAG Planner           :p5_1, after p4_3, 6d
    Knowledge Graph & Memory Consolidation  :p5_2, after p5_1, 5d
    section Phase 6: Desktop & UI
    Tauri 2 Bridge & Axum REST/WS API       :p6_1, after p5_2, 5d
    Attention Inbox & 8-View Panel          :p6_2, after p6_1, 5d
```

### Detailed Phase Deliverables & Verification Criteria:

#### Phase 1: Storage & Plugin Kernel Foundation
- **Target Crates:** `phoenix-storage-surrealdb`, `phoenix-plugin-sdk`, `phoenix-plugins`
- **Deliverables:**
  1. Full SurrealQL schema initialization for SurrealDB 3.x with Graph edge constraints.
  2. Plugin manifest parser validating `phoenix.plugin.yaml` against JSON Schema.
  3. Reversible effect lifecycle (`Effect::RegisterTool`, `Effect::RegisterService`, `Effect::RegisterHook`).
- **Exit Criteria:** A valid `phoenix.plugin.yaml` loads, registers capability metadata in SurrealDB, and cleans up on unmount.

#### Phase 2: Proactive Execution Engine (PPEE)
- **Target Crates:** `phoenix-superagent` (`intake`, `eval`, `policy`, `dispatch`, `watchdog`)
- **Deliverables:**
  1. Ingestion deduplicator with cryptographic payload hashing.
  2. 3x3 Deterministic Admission Matrix evaluator emitting `Mandate` permits.
  3. 8-tier priority stage calculus pure resolver.
  4. $N+1$ slot manager with guaranteed reserved human slot.
  5. Watchdog supervisor: 5s shell offload and 30m hard timeout reaper.
- **Exit Criteria:** Incoming events from GitHub/Feishu trigger automated evaluation, allocate worker slots without human starvation, and generate audit records.

#### Phase 3: Sandboxed Plugin Execution Fabric
- **Target Crates:** `phoenix-wasm-runtime`, `phoenix-process-host`, `phoenix-bwrap`
- **Deliverables:**
  1. Wasmtime WASI runtime host with memory limits, virtual filesystem jails, and network allowlists.
  2. Native bubblewrap container sandbox manager for unprivileged Linux execution.
  3. Standardized MCP client & server protocol bridges over STDIO and SSE.
- **Exit Criteria:** A WASM plugin executes `web.search` and writes artifacts to virtual storage without escaping process boundaries.

#### Phase 4: Universal Capability Plugins (The First 10)
- **Target Plugins:** `plugins/research/*`, `plugins/browser/*`, `plugins/documents/*`, `plugins/coding/*`
- **Deliverables:**
  1. `phoenix.research.web`: Brave/Tavily search and Readability DOM extraction.
  2. `phoenix.browser.session`: Playwright/CDP headless browser controller with visual grounding.
  3. `phoenix.documents.pdf`: Sandboxed PDF parser, text extractor, and KaTeX report generator.
  4. `phoenix.coding.git`: Isolated `git worktree` manager, test runner, and auto-merge engine ($<200$ line check).
- **Exit Criteria:** A multi-step request ("Research X, generate a spreadsheet and PDF report, push a Git PR") executes using distinct plugins.

#### Phase 5: Graph-Native Orchestration & GraphRAG Memory
- **Target Crates:** `phoenix-graphrag`, `phoenix-memory`, `phoenix-superagent`
- **Deliverables:**
  1. Goal decomposition engine creating dependency DAGs in SurrealDB (`depends_on`).
  2. Multi-hop knowledge graph with contradiction detection and source provenance.
  3. Working, Episodic, Semantic, Procedural, and Relational memory consolidation pipelines.
- **Exit Criteria:** The DAG orchestrator resolves prerequisites, runs parallel branches, detects cycles, and resumes checkpoints after an interrupted host restart.

#### Phase 6: Tauri 2 Desktop & Human Attention Interface
- **Target Apps:** `apps/desktop/`, `apps/frontend/`
- **Deliverables:**
  1. Tauri 2 native desktop shell binding to Axum control plane.
  2. React + Vite 8-tab management panel:
     - **Attention Inbox:** Displays only items needing human action (approvals, blocked tickets, active questions).
     - **Execution Board:** Real-time stage matrix, active concurrency slots, worktree inspector.
     - **Knowledge Graph Viewer:** Interactive node-link graph visualization.
     - **Prompts & 3-Way Diff:** 8-layer assembly visualizer and 1-click update updater.
  3. SurrealDB `LIVE SELECT` WebSocket bridge streaming real-time stage transitions with zero polling.
- **Exit Criteria:** End-to-end user experience where goals are tracked in real-time, approvals are confirmed in 1 click, and artifacts are previewed directly in desktop UI.

---

## 9. Conclusion
By uniting **DeepSeek's attention-conservation proactive execution model**, **SurrealDB's multi-model graph and live query engine**, and **Phoenix's hyper-modular Rust plugin fabric**, Phoenix establishes the definitive blueprint for a secure, universal, and truly autonomous Super-Agent platform.
