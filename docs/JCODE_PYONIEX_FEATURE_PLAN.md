# JCode → Pyoniex AI Agent: Advanced Feature Adoption Plan

**Status:** Proposed feature plan  
**Prepared:** 2026-10-25  
**Reference:** [`1jehuang/jcode`](https://github.com/1jehuang/jcode), `master` snapshot `b09a8a5ff78f61c8d10b6da20ebff718aa313bec` (2026-10-25)  
**Target:** Pyoniex/Phoenix Rust workspace in this repository  
**Scope:** User-visible and operational capabilities worth implementing or strengthening. This plan deliberately does not optimize for speed or RAM; efficiency is treated as a quality attribute, not the feature-selection criterion.

**Implementation log:** The first code slice is present: a bounded phase/lane/item plan compiler, `POST` and `GET /api/goals/{goal_id}/plan/hierarchical`, and a projection that joins persisted task links to live task state. It writes through the existing `TaskRepository` (including its SurrealDB adapter), stores compact hierarchy metadata alongside the authoritative task DAG, caps the serialized hierarchical plan below the SurrealDB storage bound, and preserves explicit operator activation. The SurrealDB swarm adapter is wired into `SurrealRepositories` and `AppState`; the main `/api/swarms` handlers use owner-scoped repository methods; membership changes, state transitions, start assignment, assignment-aware claiming, task/swarm edges, events, and terminal settlement are persisted. `start_swarm` validates active goals and strategy constraints, filters dispatchable members, assigns role-matched or least-loaded bots, and creates the assignment relation transactionally. The generic worker pool can claim assigned tasks, while the orchestrator dispatches them to their persisted bot identity; claims also honor bot dispatch state and per-bot concurrency, plus the swarm concurrency limit. Settlement accounts for terminal task outcomes and has partial enforcement for task-count, wall-clock, input/output/total-token, and cost limits. Versioned shared swarm plan revisions have owner-scoped list/propose/review API paths and durable SQLite and SurrealDB records. Approval now parses and compiles the proposed hierarchical plan, then installs its flat executable task DAG and hierarchy metadata in the same transaction as plan approval for both SQLite and SurrealDB. Approval refuses stale revisions and non-planning goals/swarms. Revisions preserve task IDs by stable task key and reconcile an existing DAG only when the prior approved plan identity map exactly matches the stored task set and every task remains unstarted, unassigned, uncancelled, and free of run/event/comment/attachment/swarm-assignment history; both SQLite and SurrealDB validate and replace the graph atomically. Legacy or progressed tasks fail closed with an actionable conflict. SQLite events are appended through the existing sequence helper; SurrealDB records an event in the same database transaction. The agent runtime already checks and updates a shared swarm budget at model and tool boundaries, and the orchestrator injects the durable swarm budget snapshot into dispatched agents. A task checkpoint endpoint now appends bounded progress summaries and artifact references to the swarm's existing ordered event stream; both storage adapters enforce swarm ownership and assignment validation, and SurrealDB increments the event sequence transactionally. Expired lease recovery now selects another active, unpaused member bot with available concurrency, prefers a role match and then the least-loaded candidate, and records prior/new assignments in both task and ordered swarm history. If no replacement member qualifies, recovery clears the bot assignment so the generic worker pool can retry it while retaining the task-to-swarm relation. This logic is shared by the periodic sweep and SQLite's claim-time expired-lease sweep. `git diff --check` passes. The SQLite storage crate compiled successfully. A completed `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` also passed after fixing adapter visibility, imports, and transaction closure ownership issues; the latest `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-cli` passed with existing workspace warnings. This is meaningful progress, not complete JCode parity. Checkpoint artifact creation and retry references now require SurrealDB lineage validation; live database behavior remains unverified. SurrealDB pre-write intents now cover `fs_write` and `apply_patch`; shell, external integration mutations and live database conflict behavior remain open. Thread export/import, compaction/context archives, and scoped memory controls already exist in Phoenix and should not be counted as missing.

**Checkpoint visibility and retry recovery:** `GET /api/swarms/{swarm_id}/tasks` and `/graph` now project the latest checkpoint for each task from the newest 500 swarm events and explicitly report when that event window is truncated. Graph dependencies and conditional routes are read through the owner-scoped `TaskRepository`, so this view works with SurrealDB instead of reaching directly into the SQLite store. Retried task executions receive the latest persisted checkpoint summary as bounded, explicitly untrusted context. Checkpoint artifact references are revalidated against SurrealDB lineage before inclusion in retry context; malformed, missing, or unavailable references are excluded and counted. The CLI worker injects the selected `SwarmRepository` and SurrealDB artifact repository so recovery reads use the same durable backend as task assignment. Explicit operator reassignment is implemented for non-running tasks: failed work can be routed to an active swarm member while retry allowance remains, with checkpoint and task/swarm event history retained. The bundled operator workspace exposes per-swarm task inspection, checkpoint/result context, and reason-required reassignment to another dispatchable bot. Expired leases are swept at startup through the selected task repository, and SurrealDB gets a cancellable five-second recovery loop so recovery targets the primary engine instead of the SQLite compatibility store. Explicit exhausted-task salvage is an audited operation in SQLite and SurrealDB: it requires a failed task at its retry limit, increments the allowance by one, preserves run/task history, and records task and swarm events. The operator UI offers this separately from ordinary reassignment and requires a reason. The workforce screen lists approved and proposed swarm plan revisions, accepts hierarchical JSON plan proposals with a rationale, and exposes explicit approve/reject actions backed by owner-scoped revision APIs. Expired-lease recovery replaces lost workers when another eligible member bot is available and records the transition in task and swarm history; otherwise, it clears the bot assignment for generic-pool recovery.

**SurrealDB-only artifact provenance and checkpoint evidence:** Added an owner-scoped `ArtifactRepository` contract with its production adapter implemented only by SurrealDB. Tool writes and applied patches record SHA-256 content digests, previous digests, run/thread identity, path, tool, size, and timestamp in the `artifact_lineage` table. The Surreal transaction derives the artifact owner from its run or thread record; API lineage reads and checkpoint verification scope queries to the authenticated principal. SurrealDB is the only backing store for this feature: CLI and API injection use the selected Surreal repositories, and artifact read APIs return `503` when that repository is unavailable rather than falling back to SQLite. Swarm checkpoint artifacts now require `{ "path": "relative/path", "digest": "<sha256>" }`; the API validates normalized relative paths and confirms that the authenticated owner has a matching digest in SurrealDB before appending the checkpoint event. Missing lineage returns `422`; missing SurrealDB repository returns `503`. `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` passes with existing workspace warnings. No live SurrealDB transaction or authenticated multi-user runtime flow was exercised.

**Artifact deletion provenance:** Applied-patch deletions now append a `deleted_file` lineage event with the SHA-256 of empty content instead of falsely recording the deleted file's former bytes as a new artifact. This makes the lineage's latest state accurately represent a tombstone. Validation is included in the selected-crate compile; live SurrealDB behavior remains unexercised.

**Concurrent lineage ordering:** SurrealDB now maintains a deterministic owner/path guard row and increments its sequence in the same transaction that reads the previous digest and inserts the new lineage record. Lineage reads order by this sequence rather than timestamps, preventing same-path writes with equal timestamp precision from producing an ambiguous predecessor chain. The guard/table schema is additive; existing lineage records receive the default sequence value during schema evolution. This compiles against the selected SurrealDB adapter, but transaction contention behavior still needs live database verification.

**Retry-time artifact verification:** The swarm task executor now receives the selected artifact repository and rechecks every checkpoint `{path,digest}` reference before building retry context. Only lineage-backed references are injected; malformed, stale, or missing references are omitted and counted. When the selected backend has no SurrealDB artifact repository, no references are presented as verified. This keeps retried agents from treating unverified checkpoint paths as durable outputs.

**Pre-write coordination intents:** Added an owner-aware `FileIntentRepository` contract and SurrealDB-only adapter. Before `fs_write` and every source/target path in `apply_patch` is mutated, the tool acquires an intent under a transaction that serializes reservations, expires stale intents after ten minutes, and refuses overlapping writes. Intents record actor run/thread, path scope, operation, tool, outcome, and timestamps in SurrealDB. Reservations remain active through artifact-lineage persistence, then close as succeeded/failed; partial patch changes are also recorded before a failed intent closes. `shell_exec` reserves the current working-directory subtree for its bounded execution, and managed `exec_command` sessions retain that subtree reservation until terminal polling closes it; polling renews the lease. MCP and external-plugin calls now require SurrealDB intent storage and reserve the owner-wide `**` scope for the call, blocking concurrent workspace writes and other external calls. If an external call returns an error, its intent stays active and visible until lease expiry because a remote error does not prove that no side effect occurred. Added owner-scoped `GET /api/file-write-intents?active=true&limit=100` inspection plus `POST /api/file-write-intents/{intent_id}/reconcile`, which only resolves an expired active lease, requires an operator reason, writes the decision and actor into the intent, and appends an immutable SurrealDB resolution event in the same transaction. Neither endpoint falls back to SQLite. Completion and heartbeat mutations include the repository owner in their predicates. `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` passed on 2026-10-26 with existing workspace warnings; no live SurrealDB conflict/recovery scenario has been run. Filesystem mutations made externally outside Phoenix's workspace cannot be inferred from generic MCP/plugin schemas and need declared targets or provider-specific side-effect reconciliation.

**Verification:** `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` completed successfully with existing workspace warnings; the executor/CLI retry-recovery wiring also passed `cargo check -p phoenix-orchestrator -p phoenix-cli`. The handoff and safe DAG reconciliation implementations passed `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` with existing workspace warnings. SurrealDB startup and periodic lease recovery passed `cargo check -p phoenix-cli` with existing workspace warnings. Operator handoff and exhausted-task salvage UI syntax passed `node --check apps/web/public/assets/workspace.js`. The one-time salvage endpoint and both storage adapters passed `cargo check -p phoenix-storage -p phoenix-storage-surrealdb -p phoenix-api` with existing warnings; the latest SQLite/SurrealDB/CLI check also passed with workspace warnings, and `git diff --check` passed.

> **Name clarification:** This document assumes “JCode” means the Rust coding-agent project at `1jehuang/jcode`, not a JSON library or another similarly named project.

## 1. Executive summary

**Additional implementation log (2026-10-26, unverified):** Assessment iteration routes verify the requested assessment belongs to the goal in the URL and the authenticated owner before returning history or writing an observation. An owner-scoped run recovery snapshot now combines active runs with each run's latest journal event. The run inspector includes explicit resume actions. Written without compilation or verification per the user's request.

**Additional implementation log (2026-10-26, unverified):** Added a SurrealDB-only measurable goal-assessment ledger. Definitions capture metric, direction, baseline, target, tolerance, minimum improvement, iteration limit and patience; append-only iterations retain evidence and update best value, stale-iteration count and terminal state transactionally. Owner-scoped API endpoints create/list assessments and record/list iterations, returning `503` if SurrealDB assessment storage is unavailable. Added `GET /api/providers/diagnostics`, which reports configured model/provider metadata, declared capabilities, fallback configuration and enabled status without exposing credentials. Per the user's instruction, these changes were written without compilation or verification. Assessments remain an API/storage primitive; automatic invocation from the agent loop and a dedicated UI are not yet implemented.

JCode is a Rust agent harness whose distinctive value is not one isolated model feature. Its strongest product pattern combines persistent agent sessions, coordinated swarms, explicit agent communication, durable hierarchical plans, a broad provider/tool ecosystem, resumability, context and memory management, terminal-native interaction, and self-development workflows.

Pyoniex already has substantial foundations: a Rust agent loop, persistent conversations and runs, task DAGs and worker leases, bots and swarms, DM/inbox and topic posts, tool policy and approval parking, MCP, skills/plugins, memory, browser/research, checkpoints, event replay, and a web UI. The most valuable work is therefore to **complete the missing operating loop around those foundations**: make swarm plans and recovery durable and inspectable, improve cross-agent coordination and evidence-based integration, make sessions resumable across failures and providers, provide explicit memory scopes and retrieval controls, and surface plans/agents/tool permissions in real time.

### Recommended priority order

| Priority | Workstream | Why it matters to Pyoniex | Suggested disposition |
|---|---|---|---|
| P0 | Durable swarm plan, lifecycle and recovery | Converts existing task/swarms primitives into dependable multi-agent execution | Implement as the next major capability slice |
| P0 | Agent-to-agent coordination and conflict awareness | Prevents duplicate or incompatible work; Pyoniex already has messaging primitives | Extend DM/inbox/events with ownership, file intents and scoped broadcasts |
| P0 | Resume, checkpoints and provider/session import | Makes work recoverable across restart and harness changes | Build on current run journal/checkpoints; add resumable snapshots/import adapters |
| P1 | Evidence-aware task assessment and iterative plans | Reduces false completion and turns plans into measured work | Add criteria/evidence to task DAG and verification queue |
| P1 | Memory scopes, semantic relevance and learning controls | Personalizes agents without leaking irrelevant or stale context | Extend Phoenix memory with project/agent/team scopes and transparent recall |
| P1 | Dynamic tool discovery and MCP lifecycle UX | Keeps large tool catalogs useful while preserving governance | Improve existing tool search/catalog and MCP management |
| P1 | Unified live operator workspace | Gives the user visibility and control over runs, swarm, plans, approvals and artifacts | Add real-time web views/API snapshots/events |
| P2 | Provider portability and auth improvements | Expands where Pyoniex can run and reduces lock-in | Add provider adapters and credential diagnostics where gaps exist |
| P2 | Optional ambient/overnight operation | Enables background work under explicit policy and review | Extend scheduler only after approval/safety lifecycle is complete |
| P2 | Voice, richer rendering and artifact UX | Improves accessibility and makes results easier to consume | Add modularly to the current frontend/tool surfaces |

## 2. Evidence base and method

The source was identified as `https://github.com/1jehuang/jcode`, the Rust coding-agent harness. Its default branch was checked through the GitHub API and the branch head was resolved with `git ls-remote`; the source snapshot was downloaded from the branch archive after a full Git clone stalled. The current workspace already contained a partial empty clone directory, so the archive was extracted under `jcode-reference/jcode-master/` for code and documentation inspection.

Primary JCode references inspected include:

- `README.md` — product overview, swarm summary, providers/OAuth, self-development, high-level performance claims.
- `docs/SWARM_ARCHITECTURE.md` — roles, lifecycle, plan updates, communication, file touch awareness, worktree grouping and swarm UI.
- `docs/HARNESS.md` — phases/lanes/items plan hierarchy, tool output/context shaping and hill-climbable assessment.
- `docs/MEMORY_ARCHITECTURE.md` — local scoped memory, relevance decisions, pending context and privacy boundaries.
- `docs/MCP_REMOTE.md` — local and remote MCP transports, OAuth, cached schemas and asynchronous connection lifecycle.
- `docs/SAFETY_SYSTEM.md` — permission-request concepts for unattended work (document is marked design; do not assume every design item is shipped).
- `docs/SESSION_HIBERNATION.md` — resumable UI state and safe release of derived caches.
- Rust workspace crates including `jcode-agent-runtime`, `jcode-compaction-core`, `jcode-command-risk`, `jcode-swarm-core`, `jcode-tool-core`, `jcode-tool-types`, `jcode-storage`, `jcode-provider-*`, `jcode-memory-types`, `jcode-plan`, `jcode-task-types`, `jcode-harness-api`, and `jcode-tui-*`.

This is a product and architecture analysis, not a claim that every documented JCode capability has been independently exercised. Some JCode docs are design/history and identify removed or planned concepts. The proposed plan distinguishes reusable concepts from implementation assumptions and does not recommend copying JCode source code. JCode is MIT-licensed; before porting code rather than ideas, preserve license notices and review dependency and file-level provenance.

## 3. Pyoniex baseline and gap map

Pyoniex is already a large Rust workspace. Relevant existing modules include:

- **Agent and execution:** `crates/plugins/agents/phoenix-agent`, `crates/platform/runtime/phoenix-runtime`, `crates/plugins/learning/phoenix-harness`, `crates/plugins/delegation/phoenix-orchestrator`, `crates/plugins/scheduling/phoenix-pipeline`.
- **Workforce:** `crates/hosts/phoenix-api/src/workforce.rs`, `crates/plugins/delegation/phoenix-orchestrator/src/`, `crates/kernel/phoenix-events`, persisted bots, task planning, workers, swarms, inbox/DM, kill switch and verifier-gated task review.
- **Tools and policy:** `crates/plugins/tools/phoenix-tools`, `crates/phoenix-toolsets`, `crates/compat/security/phoenix-execpolicy`, `crates/platform/security/phoenix-sandbox`, `crates/platform/security/phoenix-security`, `crates/phoenix-approvals` (agent approvals module is under `phoenix-agent`).
- **Integrations:** `crates/plugins/tools/phoenix-mcp`, `crates/kernel/phoenix-plugins`, `crates/plugins/tools/phoenix-skills`, provider abstractions in `crates/plugins/models/phoenix-models`.
- **Memory and intelligence:** `crates/plugins/memory/phoenix-memory`, `crates/compat/utilities/phoenix-brain`, `crates/compat/graph/phoenix-codegraph`, `crates/compat/learning/phoenix-epistemic`, `crates/plugins/learning/phoenix-learning`, `crates/plugins/learning/phoenix-research`.
- **Operator surfaces:** `apps/frontend`, `apps/web`, `crates/hosts/phoenix-api`, `crates/hosts/phoenix-web`, `crates/hosts/phoenix-cli`.

The repository README and docs report a working early foundation and explicitly describe several boundaries: swarm budget checks may not stop an already-running provider call from overshooting; the worker parks output for explicit verification; task roles guide prompts rather than adding privileges; shell execution requires an explicit trusted-local configuration and is not OS isolation; and interactive approval/session grants are currently in-memory. The roadmap below treats these as concrete gaps to close, not as accusations that the corresponding feature does not exist.

| Capability | Pyoniex today (repository documentation) | JCode concept | Recommended work |
|---|---|---|---|
| Multi-agent | Durable bots/swarms, role-based plans, bounded task workers, DMs/inbox and kill switch | Swarm lifecycle, direct coordination, shared plans, recovery and status graph | Strengthen durable plan ownership, lifecycle events, task handoff and conflict handling |
| Plan model | Validated DAG and model-generated plan; user activates; verification queue | Phases → lanes → ordered items; parallel lanes; evolving plan | Add phase/lane hierarchy, criteria, checkpoints and reviewed plan revisions |
| Context/memory | Memory crate, context archive and retrieval surfaces | Scoped local memory, relevance selection, pending context, compaction | Add scope hierarchy, provenance, confidence, retention and operator recall controls |
| Tool ecosystem | Many built-in tools, MCP, skills, plugins, tool search | Large native toolset, MCP variants, dynamic schema discovery | Improve reliable tool catalog/search, remote MCP auth/lifecycle, per-tool governance |
| Safe operations | Tool policy, approvals, sandbox adapters, checkpoints, side-effect journal | Risk classification and human review, especially for ambient actions | Unify approval classification with durable grants and unattended-mode boundaries |
| Session reliability | Persistent runs/events, cancellation, startup recovery | Sessions, resume, imports, server/client split, idle hibernation | Add resumable runtime snapshots, explicit import/export and recoverable task checkpoints |
| Product UI | Next.js console with chat/workforce/review surfaces | Rich TUI, swarm/plan widgets, resume picker, renderers | Add real-time swarm and DAG views, resumable session picker, activity summaries |
| Providers | OpenAI-compatible, Anthropic, Ollama stated in README; broader modules may exist | Broad provider ecosystem and multiple OAuth routes | Inventory actual adapters; fill parity gaps through the existing provider trait |
| Ambient work | Automations/scheduler and always-on design docs | Ambient/overnight concepts with a safety review queue | Make optional background runs observable, bounded, permission-gated and resumable |

## 4. Proposed feature specifications

### 4.1 Durable swarm control plane (P0)

**User value:** A user can start a multi-agent task, see what every worker is doing, change scope safely, recover a failed worker, and receive a trustworthy integrated result.

**Capabilities to implement or strengthen:**

1. **Canonical swarm entity and plan versioning**
   - One durable swarm record with coordinator identity, member/session links, state, budget, workspace/repository scope, creation metadata and event cursor.
   - A versioned shared plan separate from each agent's private todo list.
   - Plan revisions proposed by workers with a rationale and diff; coordinator/operator approval before changes affect other workers.
   - Explicit participant membership and a sync operation so new/recovered agents receive the current approved plan.
2. **Lifecycle model**
   - Normalize states such as `spawned`, `ready`, `running`, `blocked`, `completed`, `failed`, `stopped`, `crashed`, and `recovering`.
   - Persist heartbeat/lease, last activity, current task, last checkpoint, stop reason and retry history.
   - Handle disconnects, process restarts and coordinator loss without orphaned assignments.
3. **Bounded hierarchy and ownership**
   - Keep Pyoniex's initial worker fan-out bounded. Make parent-child ownership explicit and define whether nested delegation is enabled per policy.
   - Limit who may stop/reassign workers; enforce authorization on the server, not just prompts.
   - On parent loss, reparent children to a valid ancestor/coordinator or mark them recoverable; never leave ambiguous ownership.
4. **Explicit work handoff**
   - Support retry same worker, reassign to existing worker, replace after state checks, and salvage with the previous checkpoint/context attached.
   - Preserve task attempts and distinguish retryable failure, permanent failure, cancellation, budget exhaustion and partial completion.
   - Require the worker's final report to include outcome, artifacts, evidence/validation, risks and follow-up.
5. **Budget and completion semantics**
   - Enforce the swarm budget at model/tool call boundaries, not just when claiming the next task.
   - Define what task-level completion means and verify against configured acceptance evidence before marking complete.
   - Surface partial success and budget exhaustion separately from success/failure.

**Suggested Pyoniex landing zones:** extend `phoenix-orchestrator` and workforce APIs; persist new version/checkpoint data through the established storage layer; publish lifecycle/plan events through `phoenix-events`; keep API transport in `phoenix-api`; provide orchestration views in `apps/frontend`.

**Acceptance criteria:** restart the runtime during a multi-worker run and recover a coherent swarm view; reject unauthorized plan/stop/reassign operations; demonstrate versioned plan proposals and approval; prove a budget stops a worker before its next provider/tool call; recover failed work with an explicit handoff; and show that a task cannot become verified from model prose alone.

### 4.2 Agent communication, intent and conflict awareness (P0)

**User value:** Workers coordinate without flooding the user or silently overwriting each other's assumptions.

1. Extend existing DM/inbox/topic events with sender/recipient identity derived from the authenticated runtime session, not model-supplied identity.
2. Add subtree-scoped broadcasts and swarm membership discovery; keep cross-swarm communication opt-in and DM-only.
3. Deliver messages as queued soft interrupts at safe points; an idle/completed agent should not unexpectedly start a new turn unless assigned or explicitly woken.
4. Add compact status snapshots (always available), activity summaries (bounded), and explicit full-context reads (expensive and audited).
5. Emit **tool intent** before mutating work (e.g. intended file area or operation category), then actual file-touch events after action. This gives nearby workers an early warning.
6. Implement optimistic conflict detection: overlapping file touches, changed base digests, stale task inputs and conflicting artifacts should notify involved agents and prompt resolution. Use worktrees for isolation when risk warrants; do not require worktrees for every task.
7. Add integration ownership: a designated integrator/worktree manager assembles changes, handles conflicts and reports the final diff. The coordinator plans and monitors but need not perform every merge.

**Suggested landing zones:** `phoenix-orchestrator`, `phoenix-events`, `phoenix-tools` / unified execution wrappers, checkpoint/artifact lineage, and frontend workforce activity views.

**Acceptance criteria:** show a live activity/status feed with bounded output; a file-touch overlap creates a visible conflict event; a worker message reaches only its authorized scope; agent messages remain durable/replayable; and integration reports changed files, conflict resolutions and validation evidence.

### 4.3 Hierarchical plans, checkpoints and measurable work (P1)

**User value:** Larger goals become understandable work units that can be parallelized, resumed and evaluated against observable outcomes.

1. Add a plan representation `phases → lanes → items`. Phases execute in order; independent lanes inside a phase may run in parallel; items inside one lane run in order. Allow explicit cross-lane dependencies using stable `phase.lane.item` task keys, validate references before compilation, and reject cycles/forward references.
2. Keep flat tasks as a compatibility view for existing APIs and workers. Persist stable item IDs and use targeted updates rather than replacing the entire plan on each edit.
3. Support dependencies, priority, owner, role, scope, status, confidence, acceptance criteria, expected artifact and evidence links.
4. Record checkpoints for meaningful progress (plan accepted, artifact produced, review passed, integration complete). A checkpoint contains a concise state summary and durable artifact references, not a raw unbounded transcript.
5. Permit workers to propose new items or dependency changes, but require review before those changes alter shared execution.
6. Add an optional **hill-climbable assessment**: define a measurable target, a repeatable evaluation procedure, baseline, iteration results and a stop condition. Support software tests, schema checks, manual review and domain-specific evidence without assuming a test suite exists.
7. Preserve human verification and explicit acceptance for high-impact changes; model confidence is metadata, never evidence by itself.

**Suggested landing zones:** extend task/goal schema and plan APIs in `phoenix-orchestrator` / `phoenix-api`; share plan types through `phoenix-contracts`; render phase/lane hierarchy in frontend; connect evidence to `phoenix-evals`, artifacts and task verification.

**Acceptance criteria:** an existing flat DAG loads without data loss; phases run in order while independent lanes can execute concurrently; plan edits are versioned; checkpointed work resumes after process restart; acceptance evidence is visible per item; and a completion assessor can return “not enough evidence”.

### 4.4 Session continuity, import/export and recovery (P0)

**User value:** Long work survives process/provider failure and can be continued from another Pyoniex session or compatible coding harness.

1. Separate canonical session state from provider-specific request messages and UI-only derived caches.
2. Persist session snapshots at safe boundaries: user turn, tool completion, approval wait, compaction, checkpoint and graceful stop.
3. Store message/tool-call correlation, provider state where portable, active plan/task assignment, pending approvals, memory injection IDs, workspace identity and artifact checkpoints.
4. Add resume listing with metadata and preview (project, last activity, run state, model/provider, pending approval, plan/task progress), plus explicit resume/fork/archive actions.
5. Add import/export adapters for supported transcript formats. Start with read-only import and explicit source mapping; never silently replay external tool calls or approvals.
6. Recover nonterminal runs deterministically after restart: mark interrupted provider/tool operations as unknown where side effects may have happened; allow reconciliation or safe retry only when idempotency evidence exists.
7. Add context compaction with provider-aware token accounting, recent-turn preservation, stable summaries and a link back to full history. Keep original transcript/artifacts available for audit.
8. Optional idle hibernation may release reconstructible caches while preserving draft, scroll, identity and authoritative conversation. Treat it as an enhancement, not a primary feature.

**Suggested landing zones:** agent runtime, run journal, `phoenix-checkpoint`, context archive/compaction, storage, CLI and frontend session picker.

**Acceptance criteria:** kill/restart during a safe point and resume with no lost completed actions; ambiguous external side effects are surfaced rather than replayed; import produces a reviewable session with provenance; compaction retains key context and references; and archive/fork behavior is explicit and reversible where possible.

### 4.5 Memory, preferences and scoped learning (P1)

**User value:** The agent can recall useful facts and working preferences without mixing unrelated projects, agents or sensitive data.

1. Define scopes such as user/global, workspace/project, swarm/team, agent/role and session. Specify which scopes can read/write each other.
2. Store provenance, source session, created/updated times, confidence, tags, relationships, sensitivity and supersession links. Add “why recalled” metadata.
3. Add user controls to inspect, correct, forget, export and disable memories; record changes in an audit trail.
4. Support a pluggable retrieval pipeline: exact/keyword search, local vector retrieval where configured, graph links and/or a relevance-decision provider. Keep each strategy explicit in configuration and disclose when query/memory text leaves the machine.
5. Use asynchronous bounded recall and inject selected memories only at fresh-turn boundaries. Cap count and bytes; avoid repeatedly adding the same memory in one session.
6. Separate memory **writing/learning** from memory **recall**. User corrections and preferences should be first-class. Any periodic extraction should be opt-in/configurable and produce reviewable candidates.
7. Add retention/decay and conflict handling. New facts can supersede old facts; do not silently merge contradictory preferences.
8. Keep secrets out of memory by default; provide redaction/sensitivity gates before storage or remote retrieval.

**Suggested landing zones:** extend `phoenix-memory` types/service/retrieval and storage migrations; use `phoenix-epistemic` for evidence/confidence boundaries; surface controls in API and frontend.

**Acceptance criteria:** project memory never appears in an unrelated project; the user can inspect the recall rationale and delete/correct an item; stale/changed items are not injected from queued recall; remote retrieval clearly identifies data sent; and preference corrections take precedence while preserving provenance.

### 4.6 Dynamic tool discovery, MCP and integration governance (P1)

**User value:** Agents can reach useful specialist capabilities without giving every model every tool or blocking all work on slow integrations.

1. Keep a durable, searchable capability catalog with tool name, description, input schema, source, auth state, policy, risk class, health and last discovery time.
2. Advertise a small tool-search/discovery interface first; dynamically fetch full schemas or activate tools on demand. Avoid stale schema use after a server changes its catalog.
3. Distinguish built-in tools, plugins, skills and MCP tools. Give each a stable identity, version, source and trust boundary.
4. Strengthen MCP connection lifecycle: stdio and remote transports where supported, background handshakes, per-server readiness, bounded calls/timeouts, cancellation, clean shutdown, explicit OAuth login/logout and credential isolation.
5. Never follow authenticated redirects by default; bind OAuth to the expected resource and use state/PKCE where applicable. Keep tokens out of logs and committed configs.
6. Add `mcp list/test/login/logout` or equivalent CLI and API operations. A test should connect/initialize/list tools without invoking tools or an LLM.
7. Cache schemas by exact server identity and revision; replace removed schemas and make readiness visible. Preserve policy filtering before schemas are exposed to the model.
8. Add tool result shaping: bounded output, stable summaries, artifact references and full-output retrieval on demand. Keep enough provenance to audit the original result.

**Suggested landing zones:** `phoenix-tools`, `phoenix-mcp`, `phoenix-plugins`, `phoenix-skills`, tool discovery and operator CLI/UI.

**Acceptance criteria:** a slow MCP peer does not block unrelated ready tools; disconnected or removed schemas disappear from the offered catalog; remote authentication is explicit and secrets are never logged; denied tools are absent from model-visible discovery; and oversized outputs are retrievable without bloating every subsequent prompt.

### 4.7 Unified operator workspace and rich activity (P1)

**User value:** Users can understand and govern the whole agent system from the existing Pyoniex web surface.

1. Add a live **swarm graph**: coordinator, workers, worktree groups, task ownership, state and current intent. Show communication links only when useful and allow filtering.
2. Add a live **plan DAG/hierarchy**: dependency edges, phase/lane, owner, checkpoint, stale heartbeat, evidence and blocked reason.
3. Add a run/activity timeline combining model calls, tool intent/results, approvals, task transitions, messages, artifacts, checkpoints and recovery events.
4. Separate light status snapshots, bounded summaries and explicit full detail/context reads.
5. Add resume/fork/archive picker, pending approval/review queue, conflict inbox, task reassignment and kill-switch controls, all with auditable reasons.
6. Improve output rendering for Markdown, Mermaid, images, audio/document artifacts and structured info widgets where not already available.
7. Provide an accessible keyboard-driven interface and retain the existing browser UI as the main surface; a dedicated terminal UI may be a later product choice, not a prerequisite.

**Suggested landing zones:** frontend, `phoenix-api`/`phoenix-events`, web stream surfaces and artifact/document APIs.

**Acceptance criteria:** after refresh, the UI rebuilds the same current state from durable APIs; live event gaps can be replayed; sensitive context is not exposed in summary views without an explicit detail action; and actions show resulting audit events.

### 4.8 Provider and authentication breadth (P2)

**User value:** Users can choose providers/models for their account and deployment needs while sessions, tools and budgets behave consistently.

1. Inventory implemented provider adapters in `phoenix-models` and compare them with JCode's provider matrix before adding anything.
2. Prioritize missing, user-relevant providers behind one shared contract for streaming, tool calls, cancellation, usage/cost, reasoning metadata, files/images and structured output.
3. Add provider health/doctor diagnostics: credential source, auth validity, model availability, endpoint readiness, rate-limit/retry state and feature support.
4. Make credential routes explicit; do not silently fall back to another account/provider in a way that spends unexpected user funds.
5. Preserve run provenance when switching providers and support capability-aware model selection, not just a flat model list.
6. Build OAuth/device flows only when permitted by provider terms; store tokens securely and isolate them per provider/account.

**Suggested landing zones:** `phoenix-models`, `phoenix-secrets`, CLI setup flows and provider status UI.

### 4.9 Safe ambient and overnight execution (P2)

**User value:** Pyoniex can make bounded progress in the background without silently communicating, deploying, spending or changing shared systems.

1. Define a policy matrix for local/read-only actions, reversible workspace changes, external communication, remote pushes/PRs, deployment, account/security changes and destructive operations.
2. Use durable approval requests with action, rationale, target, exact scope, expiration, one-time/session grant type and outcome audit. Approval survives restart and cannot be widened by model instructions.
3. Make unattended mode opt-in per workspace and per task. Provide a global kill switch and per-bot pause/suspend.
4. Require preflight plan, wall-clock/tool/token/cost budgets, allowed tools, workspace boundaries and stop conditions.
5. Report completed work with diffs/artifacts/evidence and unresolved side effects. Unknown external effects must be reconciled, not automatically retried.
6. Schedule resumable jobs with leases, deduplication/idempotency keys and bounded retries. Notify only on meaningful completion, failure or required user action.

**Suggested landing zones:** `phoenix-automations`, `phoenix-scheduler`, approvals, security, secrets and notifications/channels.

### 4.10 Optional voice and multimodal interaction (P2)

JCode has voice and multimodal-facing crates; Pyoniex already lists audio, vision and multimodal tools. First make the current path reliable and discoverable, then add voice interaction if it matches product direction:

- Push-to-talk input with visible recording state and explicit transcription confirmation for consequential commands.
- Speech output as a user preference, interruptible and linked to the text response.
- Preserve image/audio/document provenance and connect generated files to artifact storage.
- Bound audio/model permissions and do not infer consent to external actions from voice transcription.
- Surface modality/tool availability and provider limitations through capability discovery.

## 5. Implementation roadmap

Phases are outcome-based. Calendar estimates should be assigned only after the owning team breaks each slice into reviewed tasks.

### Phase 0 — Parity ledger and contracts

- Create a source-backed JCode feature ledger with each row marked `implemented`, `partial`, `planned`, `not in scope` or `needs verification` for Pyoniex.
- Confirm which JCode source capabilities are shipped versus design-only; inspect relevant implementation/tests before treating a doc as production behavior.
- Define shared schemas for swarm lifecycle, versioned plan, task checkpoint, intent/file-touch event and resume snapshot.
- Record compatibility and migration requirements; no wire/storage breaking changes in the first slice.

**Exit:** reviewed gap matrix; contracts accepted; every proposed feature mapped to a Pyoniex owner and existing API/schema.

### Phase 1 — Swarm durability and recovery (P0)

- Persist lifecycle, ownership, heartbeat and plan revision state.
- Add restart/crash recovery and explicit retry/reassign/replace/salvage transitions.
- Enforce swarm budgets at call boundaries and preserve current verifier gate.
- Add lifecycle and plan event replay.

**Exit:** restart and failure scenarios recover deterministically; no task is silently duplicated or reported complete without evidence.

### Phase 2 — Coordination and integration (P0)

- Add scoped message routing, soft interrupt delivery, status/summary/detail read APIs.
- Add tool intent and file touch/conflict events.
- Add worktree-group/workspace isolation option and explicit integration report.

**Exit:** parallel workers can coordinate, detect overlap, hand off work and produce one reviewable integration result.

### Phase 3 — Plan hierarchy, checkpoints and assessments (P1)

- [x] Introduce a bounded phase/lane/item request and compile it into the existing flat task DAG.
- [x] Persist hierarchy metadata beside the task DAG and preserve explicit operator activation.
- [x] Add a per-item hierarchy projection joined to live task state through durable task IDs.
- [x] Add plan revision proposals and review, with atomic first-plan installation into the goal DAG.
- Add safe, versioned plan evolution after work begins; per-item acceptance criteria and checkpoints.
- Add configurable measurable assessment and evidence collection.

**Exit:** multi-phase goals resume from checkpoints and show evidence-based progress.

### Phase 4 — Session continuity and context (P0/P1)

- Implement stable resume snapshots, run recovery, session picker metadata and explicit fork/archive.
- Add import/export adapters with provenance and no implicit side-effect replay.
- Improve compaction/context archive and provider-aware usage accounting.

**Exit:** verified recovery drills pass; summaries retain key facts and link to source history.

### Phase 5 — Memory and dynamic capability discovery (P1)

- Add memory scope/provenance/privacy controls and bounded recall.
- Improve tool catalog/search, MCP lifecycle and provider/tool diagnostics.
- Add output artifacts and on-demand full-result retrieval.

**Exit:** recall and capabilities are explainable, permission-filtered, source-attributed and manageable by users.

### Phase 6 — Operator workspace and ambient operation (P1/P2)

- Add swarm/plan/activity UI, approvals and conflict views.
- Only then enable opt-in unattended/overnight jobs with durable approvals, budgets and notifications.
- Add optional rendering and voice enhancements based on user value.

**Exit:** operator can see, pause, review, resume and reconcile all active work from durable state.

## 6. Cross-cutting requirements

### Security and trust

- Agent roles and tool metadata are not security boundaries; enforce every action server-side through tool policy, user identity, workspace scope and current approval.
- Treat messages, memory, repository instructions, MCP results and imported transcripts as untrusted inputs.
- Keep secrets out of prompts, logs, checkpoints and remote memory requests; redact at the integration boundary.
- Distinguish trusted-local process execution from OS-enforced sandboxing in UI and docs.
- Record side-effect intent before external effects and reconcile unknown outcomes after crashes.

### Durability and correctness

- Define idempotency, transaction boundaries and event ordering for plans, tasks, checkpoints and approvals.
- Make every long-running process lease-bound and recoverable; do not assume in-memory state survives restart.
- Version schemas and include migrations/rollback strategy before changing persisted records.
- Provide event replay or state snapshots so frontend views can recover after disconnect.

### Privacy and operator control

- Make remote data transfer visible for providers, MCP, browser/research and memory decisions.
- Offer inspect/edit/delete/export/disable for persistent memory and imported sessions.
- Require explicit opt-in for external communication and ambient operation.

### Quality and acceptance evidence

- Use contract tests for API and event schemas, failure-injection scenarios for recovery, policy tests for authorization, and UI workflows for the operator journey.
- Feature acceptance should test user workflows and edge cases, not only internal code paths.
- A feature is not complete because a model says it is; completion needs artifacts, observed state or a human decision appropriate to its risk.

## 7. Feature selection: what is especially useful to adopt

### Highest-value differentiators for Pyoniex

1. **Recoverable swarm execution** — durable ownership, plan versions, checkpoints and explicit handoffs.
2. **Agent coordination with file-touch awareness** — turns existing DMs and task workers into collaborative work rather than parallel isolated runs.
3. **Phase/lane planning and evidence-based iteration** — maps large goals into safe parallel slices and makes progress measurable.
4. **Session portability and honest recovery** — resume/import without replaying unknown side effects.
5. **Scoped, explainable memory** — useful personalization while respecting workspace boundaries and privacy.
6. **Live swarm and plan control UI** — gives users control over complex agent work and supports trust.
7. **Dynamic tool/MCP lifecycle** — broad integrations with bounded schemas, explicit auth and server-side policy.
8. **Safe background operation** — useful only when approvals, budgets, audit and recovery are in place.

### Lower-priority or conditional adoption

- A dedicated native TUI: valuable if Pyoniex targets terminal-first users; the current web surface should be improved first unless user research says otherwise.
- Aggressive idle-memory reclamation: can improve scale, but user explicitly deprioritized resource efficiency.
- Embedding-based memory as a required dependency: avoid making one retrieval approach mandatory; expose alternatives and privacy tradeoffs.
- Replicating every JCode provider/OAuth route: only add where Pyoniex's users need it and legal/provider policies allow it.
- Autonomous self-modification: potentially useful for Pyoniex development, but gate it behind isolated workspaces, checkpoints, build/review evidence and explicit operator approval. It should not become an unrestricted production capability.

## 8. Explicit non-goals for this plan

- Rewriting Pyoniex in Rust: it is already Rust-first.
- Copying JCode wholesale or replacing Phoenix subsystems that already meet the need.
- Optimizing RAM/startup speed as the primary objective.
- Treating JCode documentation/marketing claims as proof of production readiness.
- Granting extra privileges to specialist roles or trusting LLM-generated completion claims.
- Automatically pushing, merging, deploying, messaging people or making purchases.
- Making a local vector database or one specific relevance vendor mandatory for memory.

## 9. Suggested first implementation slice

Build **Durable Swarm Plan and Recovery v1** before adding more agent roles or tools:

1. Add a versioned swarm-plan record that references existing goal tasks instead of duplicating the task system.
2. Persist task ownership, worker heartbeat, last checkpoint and failure/recovery action.
3. Define retry, reassign and salvage transitions with authorization and audit records.
4. Enforce swarm token/cost/time limits at the same boundary where current run budgets are checked.
5. Publish replayable plan/lifecycle events and add a compact API view for the frontend.
6. Add a UI panel to inspect plan, assignments, blockers and evidence, then pause/resume/reassign with a required reason.
7. Run restart, crash, duplicate-delivery, stale-lease and budget-exhaustion acceptance scenarios.

This slice compounds existing Pyoniex workforce, event, budget, verifier, checkpoint and UI investments, and establishes the durability model needed by the later features.

### Implemented foundation: hierarchical plan submission

`POST /api/goals/{goal_id}/plan/hierarchical` accepts `summary` and ordered
`phases`, each containing parallel `lanes` of sequential `items`. The compiler
validates identifiers, titles, roles, priorities, total task count, serialized
size and phase fan-in. It translates the hierarchy to the existing Phoenix task
DAG: items in a lane depend on their predecessor; the first item in each lane
of a later phase depends on every terminal item in the prior phase. The complete
hierarchy and a task-key mapping are stored inside the goal's existing plan JSON,
so there is no second execution engine or separate storage authority. The normal
goal-plan authorization, ownership, task validation and operator-activation
gates still apply.

This is a compiler/API foundation only. It does not yet supply durable plan
revisions, proposal review, live hierarchy projection in the operator UI, or
worker recovery transitions.

## 10. Source and local reference paths

- JCode upstream repository: [github.com/1jehuang/jcode](https://github.com/1jehuang/jcode)
- JCode snapshot in this workspace: `jcode-reference/jcode-master/`
- JCode swarm design: `jcode-reference/jcode-master/docs/SWARM_ARCHITECTURE.md`
- JCode harness design: `jcode-reference/jcode-master/docs/HARNESS.md`
- JCode memory design: `jcode-reference/jcode-master/docs/MEMORY_ARCHITECTURE.md`
- JCode MCP documentation: `jcode-reference/jcode-master/docs/MCP_REMOTE.md`
- JCode safety design: `jcode-reference/jcode-master/docs/SAFETY_SYSTEM.md`
- JCode session hibernation: `jcode-reference/jcode-master/docs/SESSION_HIBERNATION.md`
- Pyoniex workspace overview: `README.md`
- Pyoniex related plans: `docs/SWARMS_RS_PHOENIX_INTEGRATION_PLAN.md`, `docs/HERMES_AGENT_PARITY_PROGRAM.md`, `docs/CODEX_PARITY_PROGRAM.md`, `docs/LETTA_CODE_LAYER.md`, `docs/IMPLEMENTATION_ROADMAP.md`



**Auditable swarm task handoff:** POST /api/swarms/{swarm_id}/tasks/{task_id}/reassign accepts a target member bot and required reason. The owner-scoped SQLite and SurrealDB repositories perform assignment, dispatchability, lifecycle, lease, cancellation and retry-limit checks transactionally; terminal verified/cancelled work and running tasks cannot be reassigned. Failed tasks return to retrying only when attempts remain. Both task history and the ordered swarm event stream receive a handoff event with prior/next state, bot identities, attempt count, actor and reason. The SQLite, SurrealDB and API crates compile with this addition; only existing workspace warnings remain.
