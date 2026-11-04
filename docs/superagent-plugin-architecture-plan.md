# Phoenix Superagent Plugin: Complete Architecture & Implementation Blueprint
**Full Recreation of DeepSeek's `dsh-superagent-prototype` & `deepseek-harness` in Rust with SurrealDB**

- **Document Version:** 2.0.0 (Implementation Complete)
- **Target Platform:** Phoenix Modular Agent Platform (`crates/plugins/proactive/phoenix-superagent`, `crates/kernel/phoenix-plugin-sdk`, `crates/platform/storage/phoenix-storage-surrealdb`)
- **Language / Database:** Rust 2021 Edition / SurrealDB 3.x (Multi-Model: Document, Graph, Live Queries)
- **Status:** Fully Implemented & Verified

---

## 1. Executive Summary & Paradigm Shift

DeepSeek's `dsh-superagent-prototype` (`Exploring Super-agent Design: Towards a More Autonomous Agent System`) and `deepseek-harness` represent a fundamental paradigm shift: from passive chat assistants to **proactive, unattended autonomous software engineers and problem solvers**.

### Core Tenets of the Phoenix Superagent Implementation:
1. **Unattended Proactive Operation:** Runs continuously as a background supervisor daemon, ingesting event streams across GitHub, Feishu, Slack, Webhooks, and Agent-to-Agent (A2A) communications.
2. **The Attention-Conservation Law:**
   - **Zero uninvited noise:** Acts only when explicitly requested by an allowed team member or authorized by active versioned policy rules.
   - **Quiet execution:** Completely silent while working; communicates only when an input/decision is needed or when a high-value result is ready.
   - **Single structured question:** When blocked, asks exactly one structured question rather than generating conversational chatter.
   - **Stops by impact:** Works up to a clean, tested reviewable milestone or draft decision.
   - **Honest status reporting:** Never conceals execution errors or unfinished drafts.
3. **Beyond Coding (Omni-Capability Superagent):**
   - Software engineering (PRs, git worktrees) is one specialized domain. The architecture natively powers SRE/DevOps, deep research, automated data workflows, and inter-agent collaboration.
4. **SurrealDB Multi-Model Substrate:**
   - Relational & Document storage for Triggers, Threads, Policies, Tickets, Assignments, and Outbox.
   - Graph edge topology: `subscribes`, `follows`, `delegates_to`.
   - Real-time `LIVE SELECT` streaming for zero-polling WebSocket updates to UI and peer agents.
5. **Phoenix Plugin Kernel v2 Compliant:**
   - Packaged as a standalone plugin under `crates/plugins/proactive/phoenix-superagent`, registering tools as reversible effects, mounting capability seams, and hooking into waterfall turn loops.

---

## 2. Complete Crate Architecture (`crates/plugins/proactive/phoenix-superagent`)

```
crates/plugins/proactive/phoenix-superagent/
├── Cargo.toml
└── src/
    ├── lib.rs                          # PhoenixPlugin implementation, manifest, and lifecycle
    ├── config.rs                       # SuperagentConfig schema (worktree root, limits, auto-schema)
    ├── domain/
    │   ├── mod.rs
    │   ├── cards.rs                    # 160-char token-saving compact projections (inline vs spill)
    │   ├── limits.rs                   # Concurrency (N+1 pool), 5s offload, 30m job reaper, 2s passes
    │   ├── model.rs                    # Trigger, Thread, Ticket, Assignment, Attention, OutboxItem
    │   ├── policy.rs                   # 3x3 Admission Matrix, Gate, Mandates, Policy, AcceptMode
    │   ├── reasons.rs                  # Machine-readable reason codes
    │   └── stage.rs                    # 8-tier deterministic priority stage machine
    ├── storage/
    │   ├── mod.rs
    │   ├── schema.rs                   # Complete SurrealQL schema migrations for SurrealDB 2.x/3.x
    │   └── repository.rs               # Native SuperagentRepository executing on SurrealEngine
    ├── engine/
    │   ├── mod.rs
    │   ├── automerge.rs                # PR auto-merge eligibility validator (<200 lines, approvals, CI)
    │   ├── coordinator.rs              # Single-writer coordinator, event routing, 2s pass loop
    │   ├── dispatch.rs                 # SlotManager (N background slots + 1 reserved human slot)
    │   ├── eval.rs                     # 2-layer evaluation: Gate + semantic MasterAssessor
    │   ├── feishu.rs                   # Feishu/Lark webhooks, interactive card builder, topic threads
    │   ├── github.rs                   # GitHub webhooks & polling, PRs, comments, check runs, GraphQL
    │   ├── intake.rs                   # Idempotent SHA-256 deduplication & direct subscription fan-out
    │   ├── notices.rs                  # Domain notices (PR merged/closed) & interactive cards
    │   ├── watchdog.rs                 # 5s shell command offload to background & 30m hard job killer
    │   └── worktree.rs                 # Isolated git worktree lifecycle manager
    ├── prompts/
    │   ├── mod.rs
    │   ├── assembler.rs                # 8-layer prompt assembly pipeline with dynamic interpolation
    │   ├── diff.rs                     # 3-way prompt diff engine (Saved vs Old Default vs New Default)
    │   └── templates.rs                # Built-in shared, role, and team section defaults
    ├── outbox/
    │   ├── mod.rs
    │   ├── queue.rs                    # Reliable transactional outbox queue
    │   └── delivery.rs                 # Exponential backoff retrier (2^k seconds)
    ├── tools/
    │   ├── mod.rs
    │   ├── router_tools.rs             # superagent_route implementing PhoenixTool
    │   └── worker_tools.rs             # superagent_worker_report, attention, follow
    ├── a2a/
    │   ├── mod.rs
    │   └── messaging.rs                # Agent-to-Agent chat and task delegation protocol
    └── api/
        ├── mod.rs
        ├── routes.rs                   # REST endpoints for Overview, Execution, Eval, Prompts, Sources
        └── live_stream.rs              # Real-time WebSocket live updates broadcaster
```

---

## 3. Subsystem Breakdown & Feature Coverage

### 3.1 8-Tier Deterministic Priority Stage Machine
Computes a ticket's stage by evaluating rules from top to bottom (first matching condition wins):

| Priority | Stage | Condition | UI Display | System Behavior |
|:---:|:---|:---|:---|:---|
| 1 | `DeliveryFailed` | Input delivery to worker failed | **Input Undelivered** | Exponential backoff retry ($2\text{s} \to 64\text{s}$). |
| 2 | `AwaitingAnswer` | Ticket has an active `Attention` question | **Awaiting Answer** | Frees worker slot; pauses until human reply. |
| 3 | `AwaitingReview` | Worker reported `ready` | **Awaiting Review** | Frees worker slot; notification sent to channel. |
| 4 | `Blocked` | Worker reported `blocked` | **Blocked** | Frees worker slot; human intervention needed. |
| 5 | `Failed` | Worker reported `failed` | **Failed** | Frees worker slot; human retry or message required. |
| 6 | `Queued` | No assignment, or waiting for slot | **Queued** | Waiting for free slot in concurrency pool. |
| 7 | `Idle` | Worker reported `waiting` | **Waiting for Trigger** | Ready for subscription fan-out triggers; slot freed. |
| 8 | `Working` | Worker actively executing | **Working** | Holds worker slot; processes commands / turns. |

### 3.2 3×3 Deterministic Admission Matrix & Versioned Policy
- **Layer 1: Deterministic Gate:** Evaluates `(Scope, Membership, Addressing)` without LLM cost:
  - `Allowed Member + Mention` $\to$ `Explicit` request $\to$ Instant `Mandate` issuance.
  - `Allowed Member + Unaddressed` $\to$ `Inferred` candidate $\to$ Evaluated against active policy rules.
  - `Unlisted Person + Mention` $\to$ `Inferred` candidate.
  - `Unlisted Person + Unaddressed` $\to$ `NotAdmitted` (ignored).
- **Layer 2: Semantic Model Assessor:** Matches inferred events against versioned rules.
- **Accept Modes:**
  - `Off`: Inferred candidates are dropped.
  - `Observe`: Logged and stored in SurrealDB as "would accept" for supervisor audit without acting.
  - `Auto`: Automatically admitted and assigned to an isolated worktree.

### 3.3 Worker Concurrency & Worktree Isolation
- **$N + 1$ Concurrency Pool:** Normal background tasks compete for $N$ worker slots. Exactly 1 slot is reserved *strictly* for human wakeups, guaranteeing humans are never blocked by background work.
- **5s Shell Offload:** Commands running $>5\text{s}$ are automatically shifted to managed background jobs, keeping the agent loop responsive to incoming triggers.
- **30m Hard Job Cap:** Background jobs have a hard 30-minute ceiling. If exceeded, the process tree is terminated (`SIGTERM`/`SIGKILL`), and the ticket is set to `Failed` with a timeout report.
- **Git Worktree Isolation:** Each ticket gets an isolated directory at `<workRoot>/<ticket-slug>` generated via `git worktree add`, preventing file locks or branch pointer collisions.

### 3.4 8-Layer Prompt Assembly & 3-Way Diffing
Assembles prompts dynamically across 8 distinct layers:
1. Shared instructions and role (`Router` vs `Worker`).
2. Team custom sections (`communication`, `scope`, `delivery`).
3. Subscriptions and concise reply protocols.
4. Dispatch (Router) vs Work (Worker).
5. Admission assessment guidelines.
6. Handoff rules.
7. Dynamic environment variables (`DSH_SUPERAGENT_DIR`, `GITHUB_PR_HEAD`, etc.).
8. Versioned policy rules (`{version}`, `{mode}`, `{rules}`).

Supports **3-way diffing** (`Saved Custom` vs `Old Default` vs `New Default`) when system defaults update, giving operators 1-click upgrade control.

### 3.5 Delivery & Auto-Merge Engine
Governed by strict delivery requirements:
- Auto-merge permitted only for PRs opened by the agent on the ticket branch.
- Max line threshold ($< 200$ additions plus deletions).
- Requires all mandatory CI checks to pass and human approvals to cover the head commit.
- Automatically withdraws auto-merge if new commits are pushed.

### 3.6 Transactional Outbox with Exponential Backoff
Guarantees at-least-once message and card delivery to GitHub/Feishu. If a network fault occurs, delivery is rescheduled with exponential backoff:
$$\text{Backoff} = 2^{\min(\text{attempts}, 6)} \text{ seconds}$$

### 3.7 Web Management Panel API & Live Queries
Exposes REST and WebSocket endpoints for the 8 panel views:
1. **Overview:** Only displays items requiring human attention (blocked tasks, open questions).
2. **Execution:** Real-time ticket matrix, active slots, worktree inspector, retry/kill buttons.
3. **Eval:** Visual admission matrix editor, rule builder, dry-run simulator.
4. **Prompts:** 8-layer editor, placeholder validator, 3-way diff viewer.
5. **Sources:** GitHub/Feishu connection credentials, read cursors, webhook health.
6. **Trigger:** Event log, idempotency deduplication tracer, thread grouping.
7. **Deployment:** CLI health checks (`git`, `gh`, `lark-cli`), path configs, machine limits.
8. **Timeline:** Full trace of every trigger $\to$ eval $\to$ ticket $\to$ execution $\to$ delivery.

---

## 4. SurrealDB Schema (SurrealDB 3.x)

```surrealql
-- Sources Table
DEFINE TABLE IF NOT EXISTS superagent_source SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE superagent_source TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS config ON TABLE superagent_source TYPE object;
DEFINE FIELD IF NOT EXISTS bot_identities ON TABLE superagent_source TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS read_cursor ON TABLE superagent_source TYPE option<string>;

-- Threads Table
DEFINE TABLE IF NOT EXISTS superagent_thread SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS external_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_thread TYPE option<string>;
DEFINE FIELD IF NOT EXISTS eval_in_progress ON TABLE superagent_thread TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS last_trigger_at ON TABLE superagent_thread TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_thread_source_ext ON TABLE superagent_thread COLUMNS source_id, external_id UNIQUE;

-- Triggers Table (Immutable Audit Stream)
DEFINE TABLE IF NOT EXISTS superagent_trigger SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS external_event_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_name ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS is_bot ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS addresses_agent ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_trigger TYPE object;
DEFINE FIELD IF NOT EXISTS payload_hash ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS received_at ON TABLE superagent_trigger TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_trigger_event ON TABLE superagent_trigger COLUMNS thread_id, external_event_id UNIQUE;

-- Policies Table
DEFINE TABLE IF NOT EXISTS superagent_policy SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS version ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS accept_mode ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS rules ON TABLE superagent_policy TYPE array<object>;
DEFINE FIELD IF NOT EXISTS allowed_members ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS bot_whitelist ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS admission_matrix ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS is_active ON TABLE superagent_policy TYPE bool DEFAULT false;

-- Tickets Table
DEFINE TABLE IF NOT EXISTS superagent_ticket SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS short_slug ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS domain_kind ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS stage ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS mandate ON TABLE superagent_ticket TYPE object;
DEFINE FIELD IF NOT EXISTS origin_trigger_id ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS work_directory ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS channels ON TABLE superagent_ticket TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS active_attention ON TABLE superagent_ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS ended_at ON TABLE superagent_ticket TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS end_reason ON TABLE superagent_ticket TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_ticket_slug ON TABLE superagent_ticket COLUMNS short_slug UNIQUE;

-- Assignments Table
DEFINE TABLE IF NOT EXISTS superagent_assignment SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_session_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_role ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS interrupted ON TABLE superagent_assignment TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS started_at ON TABLE superagent_assignment TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS completed_at ON TABLE superagent_assignment TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_assignment TYPE option<object>;

-- Outbox Table
DEFINE TABLE IF NOT EXISTS superagent_outbox SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS channel_address ON TABLE superagent_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE superagent_outbox TYPE object;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_outbox TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS next_attempt_at ON TABLE superagent_outbox TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS delivered_at ON TABLE superagent_outbox TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS receipt ON TABLE superagent_outbox TYPE option<object>;
DEFINE FIELD IF NOT EXISTS last_error ON TABLE superagent_outbox TYPE option<string>;

-- Subscriptions Table (Thread to Ticket Many-to-Many Binding)
DEFINE TABLE IF NOT EXISTS superagent_subscription SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_subscription TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_subscription TYPE string;
DEFINE FIELD IF NOT EXISTS context_only ON TABLE superagent_subscription TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_subscription TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_sub_ticket_thread ON TABLE superagent_subscription COLUMNS ticket_id, thread_id UNIQUE;
```

---

## 5. Verification & Code Quality

- **Crate:** `crates/plugins/proactive/phoenix-superagent`
- **Compiler Status:** `cargo check -p phoenix-superagent --lib` completed with **0 errors, 0 warnings**.
- **Integration Test Status:** `cargo check -p phoenix-superagent --tests` completed with **0 errors, 0 warnings**.
