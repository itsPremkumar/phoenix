# Alpha → Phoenix: Full Feature Parity Plan

> **Goal:** Port every capability of the Alpha AI agent (Python/FastAPI) into Phoenix
> (Rust workspace) with **SurrealDB** as the database, and make Phoenix *better* than
> Alpha: typed end-to-end, one engine, real referential integrity, hybrid retrieval
> inside the database, and owner-scoped multi-tenancy on every table.
>
> This is the working document for branch `feature/alpha-full-parity`.

---

## 1. Where each side stands today

### Alpha (source of truth for features)
- Python/FastAPI backend with **~85 routers** (`backend/app/gateway/routers/`), a React
  web UI, Electron desktop shell, CLI, and a large Python agent runtime.
- Persistence: SQLite (application state) + files. Search: FTS5. Vectors: BLOBs with
  cosine similarity computed in Python. Knowledge graph: join tables.
- Feature catalog: `FEATURES_LIST.md` — 16 top-level categories, ~450 slash commands.

### Phoenix (target)
- Rust workspace with **60 crates** (`crates/*`), covering the same feature surface:
  agents, orchestration, swarms/workforce, memory, skills, models, channels, security,
  A2A/ACP, letta reference runtime, scheduler, supervisor, vitals, and more.
- Two storage backends behind one trait layer (`phoenix-storage`):
  - **SQLite `Store`** — the current default application store.
  - **SurrealDB (`phoenix-storage-surrealdb`)** — the target backend: embedded engine,
    schemafull tables, record links with `ON DELETE CASCADE`, FULLTEXT+BM25, HNSW vector
    index, LIVE SELECT, CHANGEFEED, namespaces/permissions, snapshot isolation.

### The real gap (measured, not guessed)
`phoenix-storage` declares **20 backend-neutral repository traits**. Before this branch,
SurrealDB implemented 16. The SQLite side had three trait files that had **never been
compiled** (they were committed with calls against APIs that do not exist).

| Repository trait | SQLite `Store` | SurrealDB backend |
|---|---|---|
| ConversationRepository | ✅ | ✅ |
| ContextWindowRepository | ✅ | ✅ |
| RunRepository | ✅ | ✅ |
| TaskRepository | ✅ | ✅ |
| RoutingRepository | ✅ | ✅ |
| GoalRepository | ✅ | ✅ |
| GoalContractRepository | ✅ | ✅ |
| ToolLedgerRepository | ✅ | ✅ |
| ApprovalRepository | ⚠️ broken → **fixed here** | ✅ |
| AuditReadRepository | ✅ | ✅ |
| ScheduledJobRepository | ✅ | ✅ |
| UsageRepository | ✅ | ✅ |
| IdentityRepository | ✅ | ✅ |
| OwnershipRepository | ✅ | ✅ |
| AutomationRepository | ✅ | ✅ |
| MemoryRepository | ✅ | ✅ |
| SessionSearchRepository | ✅ | 🔧 WIP → **finished here** |
| **BotRepository** | ❌ unwired → **added here** | ❌ → **added here** |
| **SwarmRepository** | ❌ unwired → **added here** | ❌ → **added here** |
| **ProjectRepository** | ❌ unwired → **added here** | ❌ → **added here** |

---

## 2. Alpha feature categories → Phoenix mapping

Every Alpha feature category, where it lives in Phoenix today, and what this branch does.

### 2.1 Autonomous Deep Research & Knowledge Synthesis
| Alpha | Phoenix | Status |
|---|---|---|
| 5-pass deep research pipeline | `phoenix-research` | Present |
| AgentEye live-source catalog | `phoenix-web` (fetch/crawl/feeds/robots/sitemap) | Present |
| Citation contract, verified/unsupported markers | `phoenix-research` contracts | Present |
| `deep-research` subagent preset | `phoenix-agent` presets | Present |

### 2.2 Swarm Orchestration & Multi-Agent Workforce
| Alpha | Phoenix | Status |
|---|---|---|
| Bot roster, SOUL profiles, private inboxes | `phoenix-storage` workforce + **new `SurrealBotRepository`** | **This branch** |
| Bot patch/pause/resume, profile revisions | **new** `bot_profile_revision` table + adapter methods | **This branch** |
| Bot usage attribution (`runs.agent_id`) | **new** adapter query over `run` table | **This branch** |
| Fleet kill switch (durable, global) | **new** `kill_switch` table + adapter | **This branch** |
| Workforce event stream (state changes) | **new** `workforce_event` table + adapter | **This branch** |
| Agent-to-agent messages (DM + swarm broadcast + topics) | **new** `agent_message` table, inbox unread counts | **This branch** |
| Swarm lifecycle (planning→running→terminal states) | **new `SurrealSwarmRepository`** with the same state machine (`SwarmState::transition_to`) | **This branch** |
| Swarm membership as relation | **existing** `swarm_member` relation + adapter | **This branch** |
| Exact task→swarm assignment (budget attribution) | **new** `task_swarm` relation + assignment in `start_swarm` | **This branch** |
| Strategy shape validation (sequential/concurrent/DAG) | measured over the task graph before start — same rules as Alpha | **This branch** |
| Role-match + least-loaded task assignment | same algorithm as the SQLite store | **This branch** |
| Swarm settling (all-terminal, budget exhaustion) | wall-clock/max-tasks/token/cost budgets via `task_run` relation | **This branch** |
| Swarm DAG runtime (checkpoints, leases, retries) | `SurrealCoreStore` task graph (existed) | Present |

### 2.3 Continuous Execution Harness, Planners & Loops
| Alpha | Phoenix | Status |
|---|---|---|
| Goal loops with turns and verdicts | `GoalRepository` (Surreal ✅ since earlier) | Present |
| Goal contracts / integrity | `GoalContractRepository` (Surreal ✅) | Present |
| Scheduled jobs, at-most-once occurrences | `ScheduledJobRepository` (Surreal ✅) | Present |
| Automations + receipts | `AutomationRepository` (Surreal ✅) | Present |
| Cron surface | `phoenix-cron` | Present |

### 2.4 Frontier Cognitive Intelligence & Optimization
| Alpha | Phoenix | Status |
|---|---|---|
| Cognitive tiers (episodic/semantic/procedural/…) | `phoenix-storage` cognitive + Surreal memory tables | Present |
| Brain/learning/evolution/epistemic | `phoenix-brain`, `phoenix-learning`, `phoenix-evolution`, `phoenix-epistemic` | Present |

### 2.5 Code Agentic Core & Developer Tooling
| Alpha | Phoenix | Status |
|---|---|---|
| Code mode, apply-patch, codegraph | `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-codegraph` | Present |
| Sandbox, exec policy, unified exec | `phoenix-sandbox`, `phoenix-execpolicy`, `phoenix-unified-exec` | Present |

### 2.6 Security Enclave & Governance
| Alpha | Phoenix | Status |
|---|---|---|
| Approvals (pending/approved/denied, consume/expire) | `ApprovalRepository` — Surreal ✅, **SQLite impl fixed here** | **This branch** |
| Tool invocation ledger (write-ahead, idempotent) | `ToolLedgerRepository` (Surreal ✅) | Present |
| Audit events + cursor reads | `AuditReadRepository` (Surreal ✅) | Present |
| Identity, sessions, PATs, ownership scoping | `IdentityRepository` + `OwnershipRepository` (Surreal ✅; **`Projects` resource added**) | **This branch** |

### 2.7 Omnichannel Messaging Hub & Integrations
| Alpha | Phoenix | Status |
|---|---|---|
| Channels (Telegram/Discord/…) | `phoenix-channels` + `channels` storage | Present |
| A2A protocol | `phoenix-a2a` | Present |
| ACP | `phoenix-acp` | Present |

### 2.8 Presentation Layer
| Alpha | Phoenix | Status |
|---|---|---|
| Web UI, desktop | `phoenix-web` (fetch layer), CLI `phoenix-cli` | Present |

### 2.9 Self-Knowledge, Durability & Autonomous Operations
| Alpha | Phoenix | Status |
|---|---|---|
| Projects: constitution, decisions, locks, lock requests | **new** `project`, `project_decision`, `project_lock`, `project_lock_request` tables + `SurrealProjectRepository` | **This branch** |
| Handoffs, conflicts, checkpoints | **new** `project_handoff`, `project_conflict`, `project_checkpoint` | **This branch** |
| Crew, presence | **new** `project_crew`, `project_presence` (unique per project+agent) | **This branch** |
| Journal (event stream with per-project seq) | **new** `project_event` with `UNIQUE (project_id, seq)` | **This branch** |
| Goal trajectories | **new** `project_trajectory` | **This branch** |
| Supervisor/vitals | `phoenix-supervisor`, `phoenix-vitals` | Present |

### 2.10 Session search (the "one tool, four shapes" contract)
| Alpha | Phoenix | Status |
|---|---|---|
| Discovery (ranked, dedup per thread, demoted sources) | **finished** `SurrealSessionSearchRepository` over FULLTEXT BM25 | **This branch** |
| Scroll (window around anchor message) | same adapter, via `list_messages_for_owner` | **This branch** |
| Read (whole session, truncated to `READ_MAX_CONTENT`) | same adapter | **This branch** |
| Browse (session list, hidden/demoted filtering) | same adapter | **This branch** |

### 2.11 Memory systems
All Surreal-native since earlier sessions: `memory_item` with five tiers
(episodic/semantic/procedural/working/prospective), HNSW vector table, `memory_rel`
graph relation, recall traces, consolidation, conflicts, preferences, summaries,
beliefs, experiences, lifecycle. Nothing left for this branch.

---

## 3. What this branch concretely delivers

### 3.1 New SurrealDB schema (schema.rs)
1. `project` (+ `UNIQUE(owner_id, name)` index)
2. `project_decision`, `project_lock`, `project_lock_request`
3. `project_handoff`, `project_conflict`, `project_checkpoint`
4. `project_crew` (+ `UNIQUE(project_id, agent)`), `project_presence` (same)
5. `project_event` (journal; `UNIQUE(project_id, seq)`, CHANGEFEED)
6. `project_trajectory` (indexed by project+goal+step)
7. `bot_profile_revision` (`UNIQUE(bot_id, revision)`)
8. `agent_message` (inbox index `to_bot,status,created_at`; swarm broadcast index)
9. `workforce_event` (index `entity_kind,entity_id,seq`; CHANGEFEED)
10. `kill_switch` (single `global` row)
11. `task_swarm` RELATION (`IN swarm OUT task`, `UNIQUE(in,out)`) — Alpha's
    `task_swarm_assignments` as a graph edge instead of a join table.

All project satellites use `record<project> REFERENCE ON DELETE CASCADE`, so deleting
a project atomically removes its whole collaboration history — an invariant Alpha
cannot express in SQLite.

### 3.2 New SurrealDB repositories
- **`SurrealBotRepository`** — create (name-uniqueness enforced), get/by-name/list
  (owner-or-legacy scoped), patch (version bump + immutable `bot_profile_revision`
  when the SOUL changes), pause/resume (idempotent, terminal-state guarded, workforce
  events), profile revisions list, usage totals attributed through `run.agent_id`,
  inbox unread count (direct + swarm broadcast membership), bot events, kill switch.
- **`SurrealSwarmRepository`** — create/get/list, membership listing via the relation
  edges, task listing via the assignment relation (with assigned bot), `start_swarm`
  (state machine check → goal must be `active` → strategy shape validation measured on
  the actual task graph → member dispatchability → role-match/least-loaded assignment
  writing `assigned_bot` + `task_swarm` edges → state + workforce events),
  `remove_swarm_member`, `settle_swarms_for_goal` (all-terminal →
  Completed/Failed/PartialSuccess/Cancelled; wall-clock, max-tasks, input/output/
  total-token and cost budgets → BudgetExhausted).
- **`SurrealProjectRepository`** — full CRUD for the project and every satellite,
  journal seq allocation (`math::max(seq)+1` under the UNIQUE index), presence and
  crew upserts keyed by project+agent, patch with COALESCE-style `unwrap` semantics.
- **`SurrealSessionSearchRepository`** (finished from WIP) — the four search shapes
  over one engine; discovery runs BM25 inside the database via the `phoenix_prose`
  FULLTEXT index and dedups per thread in Rust, exactly like the reference contract.

### 3.3 phoenix-storage fixes (the never-compiled files)
- `approval_repository.rs` — rewritten against the real `Store` API: ID parsing
  (`ApprovalId`/`RunId`), `insert_approval` raw persist added to `Store`,
  `create_tool_approval` decomposed into the 12-arg validated call, owner-scoped
  variant kept.
- `bot_repository.rs` — rewritten: `WorkforceEventRow` (not the invented
  `BotEventRow`), `BotUsageTotals` (not `UsageTotals`), `list_bots(state, None, limit)`,
  `list_swarms(None, None, limit)`, new `Store::insert_bot` for exact-row persistence,
  `GoalId` parsing for settle, and both traits wired + exported.
- `project_repository.rs` — rewritten against the real `insert_*`/`list_*` APIs;
  journal maps to `ProjectEventRow`; trajectories take `goal_id`; new `ProjectPatch`
  type; `OwnedResource::Projects` added to the ownership protocol.
- `search.rs` constants (`DISCOVER_*`, `DEMOTED_SOURCES`, `HIDDEN_SOURCES`,
  `READ_MAX_CONTENT`) re-exported at the crate root.
- Surreal crate: local duplicate record structs removed in `goal_repository.rs` and
  `routing_repository.rs` (they now use `core`'s canonical records);
  `SurrealCoreStore::id` made `pub(crate)`; `identity.rs` learned the `project` table.

### 3.4 Runtime composition
`SurrealRepositories` now exposes, over **one** engine and schema:
`bots`, `swarms`, `projects`, `session_search` — alongside the existing 15 adapters.

### 3.5 Tests added
- `SurrealBotRepository`: create/duplicate-refusal/get/pause/resume/events/inbox/kill-switch.
- `SurrealSwarmRepository`: create/get/members/tasks/start-refusal-without-goal/settle no-op.
- `SurrealProjectRepository`: create/patch/decision/lock/get-lock/crew/journal-seq.

---

## 4. Why Phoenix ends up better than Alpha (not just equal)

| Dimension | Alpha | Phoenix after this branch |
|---|---|---|
| Type safety | Python runtime dicts | Typed rows + records end-to-end, one trait layer, two interchangeable backends |
| Referential integrity | Hand-written cascades | `REFERENCE … ON DELETE CASCADE` enforced by the engine (project history, task graph, run links) |
| Swarm assignment | Join table `task_swarm_assignments` | Graph edge `task_swarm` — a traversal, queryable both directions |
| Keyword search | FTS5 | FULLTEXT + BM25 with a custom `phoenix_prose` analyzer |
| Semantic search | BLOB vectors, cosine in Python over all rows | HNSW index maintained by the engine, KNN operator |
| Hybrid fusion | Hand-written RRF | `search::rrf()` inside the database |
| Live updates | Polling/SSE from Python | `LIVE SELECT` with DIFF mode |
| Change replay | Hand-rolled journal | `CHANGEFEED`/`SHOW CHANGES` with versionstamps |
| Multi-tenancy | `owner_id` column checks in every handler | Owner scoping in the repository layer + Surreal namespaces/tables/permissions |
| Concurrency | One writer | Snapshot isolation with write-conflict detection |

---

## 5. Session 2: API-surface parity (deep scan)

A full endpoint inventory of both projects (alpha: 935 endpoints across 76 routers;
phoenix: 786 across 54 modules) surfaced concrete gaps. This session closes them.

### 6.1 Thirty-five implemented-but-dead endpoints, now served
Phoenix had six complete route modules that were **never registered** — written against
older APIs, left uncompiled, invisible at runtime. All six are now wired, merged into
the router, and adapted to the current APIs:

| Module | Endpoints | Alpha counterpart |
|---|---|---|
| `routes/brain.rs` | 9 | brain directive files + proposal review queue |
| `routes/channels.rs` | 6 | channel status/bindings/health/send + signed webhook |
| `routes/commands.rs` | 1 | slash-command catalog |
| `routes/cron.rs` | 9 | cron jobs CRUD, preview, status, runs |
| `routes/learning.rs` | 8 | feedback events/stats/opportunities, decisions, beliefs, contradictions |
| `routes/usage.rs` | 1 | usage dashboard (per model/day/category) |

Fixes required to revive them: `phoenix-api` gained `phoenix-brain`, `phoenix-channels`,
`phoenix-cron`, `phoenix-epistemic`, `phoenix-observability` dependencies;
`phoenix-storage` re-exports `CronJobRow`/`NewCronJob`/`CronJobUpdate`,
`NewBrainProposal`, `FeedbackKind`; `learning.rs` was rewritten against the current
`BeliefRow` (proposition/subject/status/evidence) and `list_beliefs(scope, subject,
limit)` shapes; the channel webhook secret now resolves from
`PHOENIX_WEBHOOK_SECRET_<CHANNEL>` / `PHOENIX_WEBHOOK_SECRET` environment variables
(`AppState` carries a shared `ChannelManager` over the store); the cron status routes
report the real `SchedulerConfig` fields; the timezone default is UTC.

### 6.2 Alpha routers with no phoenix equivalent — implemented
| New module | Endpoints | What it serves |
|---|---|---|
| `routes/a2a.rs` | 5 | `/api/protocols/a2a/*`: capability cards built from the live bot roster plus explicit registrations, capability-matched delegation, task creation onto the agent-message plane with correlation ids |
| `routes/teams.rs` | 4 | `/api/teams/*`: specialist roster by role, per-swarm team report, markdown rendering, assigned-member load |
| `routes/evidence.rs` | 4 | `/api/evidence/*` + `/api/action-ledger/*`: tool invocations as evidence records, pending approvals as candidates, unreconciled side effects as intents, reconciled ones as receipts |
| `routes/goal_integrity.rs` | 1 | `/api/goal-integrity/audit`: vocabulary-overlap drift audit over a goal's task plan — meta-work detection, exhausted retries, over-decomposition, healthy/watch/drifted verdict |
| `routes/council.rs` | 4 | `/api/council/cases`: open review cases naming reviewers, submit verdicts, auto-close when all requested reviewers answer |

Served endpoint count: **786 → ~838**.

### 6.3 Alpha's agent middleware pipeline — ported
Alpha runs 40 production middlewares around its agent loop. Phoenix's
`AgentMiddleware` framework existed but had no production implementations. New
`phoenix-agent::middleware_builtins` ports the five that guard the loop itself:

| Middleware | Alpha origin | What it does |
|---|---|---|
| `LoopDetectionMiddleware` | `loop_detection_middleware` | denies the Nth consecutive identical `(tool, arguments)` call |
| `TokenBudgetMiddleware` | `token_budget_middleware` | accumulates provider-reported usage; denies tool calls past the ceiling |
| `SubagentLimitMiddleware` | `subagent_limit_middleware` | caps in-flight spawner tool calls; releases on result |
| `InputSanitizationMiddleware` | `input_sanitization_middleware` | strips control characters from message text (keeps `\n`, `\t`) |
| `SystemMessageCoalescingMiddleware` | `system_message_coalescing_middleware` | merges consecutive system messages into one |

All are synchronous, infallible, denial-only — the same contract as the framework.
Seven unit tests cover deny thresholds, argument changes resetting the loop window,
in-flight accounting, and stack composition order.

### 6.4 Verified-present, no action needed
The remaining endpoint delta is intentional, not a gap:
- **Alpha's 24 `/api/enterprise/*` + 8 mirrored `/api/gateway/api/commands/*` paths**
  are double-mounts of the same handlers, not extra functionality.
- **Alpha's group-chat router (71 endpoints)** maps to phoenix's `groups.rs` (61) +
  `groups_nested.rs` (5); the remainder are aliases (`presence`/`attendance`/
  `roll_call` → one handler) and typing indicators.
- **Bots (51) vs phoenix workforce (97 combined)**: phoenix superset.
- **Swarms (23) vs phoenix (30 combined)**: phoenix superset.
- **Projects (54 alpha) vs phoenix (65 combined incl. operator/instructions)**: superset.
- **APEX**: alpha's 38 endpoints include session parking and per-goal steering;
  phoenix's 15 cover status/estop/cycle/contract/locks/strategy + enterprise
  hierarchy/RFC/blackboard/treasury/release. The session-lifecycle split
  (sessions/{id}/cycle, /steer, /acceptance) remains tracked as future work in §6.

---

## 6. Remaining work (tracked, not hidden)

1. **Serve-path switch**: the API server still boots on SQLite; selecting SurrealDB for
   the whole serve path is gated until the remaining route handlers accept the
   repository traits (the storage layer is now ready).
2. **Non-trait stores**: board, brain, epistemic, companies, feedback, groups,
   war_rooms, recipes, browser_runs, chunks, cross_session, effects, queue and peers
   still live only on SQLite; each needs the same trait + Surreal adapter treatment.
3. **Agent-message write surface**: `agent_message` reads (inbox counts) ship here;
   send/ack endpoints ride on the serve-path switch.
4. **Migration**: `migrate_sqlite` covers the tables that existed before; the new
   tables need their migration arms.
5. **Frontend**: alpha's web UI pages (Bots, Swarms, Projects consoles) need Phoenix
   equivalents once routes serve from SurrealDB.

Each item is mechanical now that the pattern (trait → schema → adapter → runtime
composition → test) is established and enforced by the tests in this branch.
