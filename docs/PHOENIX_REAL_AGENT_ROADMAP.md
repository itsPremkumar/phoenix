# Phoenix Real-Work Agent — Delivery Roadmap

**Status:** staged implementation plan; feature presence is not proof of a working capability.
**Purpose:** take Phoenix from UI-assigned tasks through safe, verifiable completion, from basic research and coding to sustained multi-step operations.

## Product outcome

A user can describe work in Phoenix's UI, see the agent plan and current state, approve consequential actions, and receive a result backed by evidence. The agent can use the configured model, web/search and code tools, remember relevant context, execute bounded workflows, recover from interruption, and report partial completion or blockers honestly. New capabilities must use Phoenix's plugin/runtime contracts, host security, and SurrealDB repositories; no feature is complete because it has a route, manifest or mock alone.

“Create and run a company” means orchestrate explicitly configured business workflows (research, planning, drafting, project/task coordination, metrics and approved integrations). Phoenix must not claim to create a legal entity, spend money, contact people, publish, or make regulated decisions without the relevant integrations, user authorization, and approval path.

## Delivery rules

- Start with the current checkout, `AGENTS.md`, architecture plan, task handoff, manifests and runtime composition. Record a baseline and preserve unrelated worktree edits.
- Pick one vertical slice per milestone: UI input → authenticated request → planned/executed run → approved tools → durable events/results → UI status/result.
- For each slice, inspect every registered feature and determine its actual runtime path. Fix reproducible defects as they appear; do not hide them by weakening tests or making availability claims from registries.
- Keep model providers, tools, memory, scheduling and integrations replaceable through declared contracts and plugin lifecycle. The host enforces authorization, approval, sandbox, budget, cancellation and output bounds.
- Persist resumable work and evidence through the owning SurrealDB repository. Define idempotency and recovery before enabling autonomous retries.
- Verify locally with focused checks, tests when requested, and runtime/UI scenarios appropriate to the capability. Record exact commands, results, environment, and unverified limits.

## Scope and operating assumptions

- This is a complete-product objective, not a time-boxed MVP. Do not drop a capability because it takes longer to build. Work through the milestones in order and keep a live gap/evidence matrix until every enabled product claim has passed its gate.
- “No budget limit” means do not cap the project scope or defer core capabilities for schedule or project-cost reasons. It does **not** mean unbounded individual runs: enforce configurable per-run token, time, tool-call, concurrency, storage, network, and output limits to prevent runaway loops and protect the machine. Let an operator raise those limits deliberately.
- Build a useful local-first agent first, then optional multi-user/team and external-provider operation. Do not make cloud accounts, paid APIs, or third-party integrations mandatory for the local core. For provider-dependent capabilities, implement the contract, local/mockable test path, setup/readiness UI and real-provider acceptance path; mark unavailable until configured.
- “Always on”, “self-healing”, “learning”, and “team collaboration” must be observable and controllable features. They do not mean hidden surveillance, silent policy changes, unattended external side effects, or agents granting themselves capabilities.
- Keep a capability matrix with columns: UI entry point, plugin ID/provider, runtime call path, grants and approvals, owner-scoped durable data, restart/recovery behavior, tests/evals, health/readiness, and evidence link. Presence in a registry is not completion.

## Milestones

### 0. Product/runtime inventory

- Map UI task entry points, API authentication, agent loop, model routing, tool registry, approvals, run/task repositories, plugins, memory, scheduler, browser/search/code execution, and integrations.
- For each feature record: plugin ID, contract/provider, config/grants, runtime construction, UI state, durable owner, tests/evals, and known gaps.
- Start Phoenix locally and capture reproducible baseline flows and failures.
- **Gate:** every user-facing capability is classified as verified working, degraded, disabled, placeholder, or unknown; one canonical owner is identified per durable domain.

#### Initial checkout evidence snapshot

This is a source inventory, not a runtime acceptance report. “Partial” means the checkout contains relevant implementation paths, while full UI-to-provider-to-durable-state behavior has not yet been demonstrated. No end-to-end capability is marked verified by this snapshot.

| Capability family | Current classification | Source evidence inspected so far | Evidence still required |
|---|---|---|---|
| Chat task intake and live result | Partial; one real provider-backed UI success verified against the active supervised service | `ChatView.tsx` submitted a fresh-chat task through the checkout's Vite UI and received the exact requested response `PHOENIX_UI_TASK_OK`. The already-running user service at `%APPDATA%\phoenix\bin\phoenix.exe` handled the run through its configured OpenRouter `nemotron` model; this UI run did not exercise the newly built `target/debug/phoenix.exe`. Durable API evidence: thread `thr_01a1c06a-dd84-7428-a602-474a7fe349f6`, run `run_01a1c06a-e0ee-73df-9a53-a3f16d398335`, state `completed`, 1 step, 40 output tokens, and 7 ordered run events ending in `run.state_changed` to `completed`. The Vite proxy returned HTTP 200 for `/api/health`, `/api/features`, `/api/ops/version`, `/api/system/vitals`, `/api/console/stats`, `/api/models`, and `/api/ready`. | Repeat with the checkout's own runtime binary and authenticated multi-owner setup; verify UI cancellation, provider failure, stream interruption/reconnect, refresh/restart replay, duplicate submission, and owner isolation. The service's run tool-capability event reported `web_search=false` and `web_read=false`; a small successful chat does not verify tool-using work. |
| Run event reconnect | Partial; backend transient-read regression passes | Frontend reconnects by `Last-Event-ID`. `phoenix-agent::runs_surface` now emits an SSE retry hint and closes without a fatal run-error event when `list_events_after` fails transiently. `cargo test -p phoenix-agent transient_event_read_failure_closes_with_retry_instead_of_run_error -- --test-threads=1` passes (1/1); the test fixture was fixed to use a valid typed `RunId`. | Force an actual event-store interruption and demonstrate same-run UI recovery; verify replay/cursor behavior across process restart and owner isolation. |
| Web research and browser | Partial; standalone browser endpoint false-success removed; canonical URL checks shared with search and fetch | The thread-scoped `/api/threads/{thread_id}/browser/*` API checks `Runs/Execute`, thread ownership, and toolset availability. The `/api/features` browser-control readiness bit now derives from whether the real `browser_navigate` tool is registered; focused test passes (`cargo test -p phoenix-api browser_capability_is_derived_from_the_registered_navigation_tool -- --test-threads=1`). This corrects a hard-coded false report; it does not enable the tool by itself. The checkout's System UI now disables browser Open unless the Gateway reports the capability enabled, a thread exists, and a URL is entered; when the active Gateway reports disabled it explains that `tools.browser = true` and the browser toolset require a Gateway restart. Verified in the checkout's Vite UI against the live service with a URL entered; Open remained disabled and no navigation was attempted. The real browser tool applies Phoenix URL checks to the requested URL. The shared URL policy canonicalizes hosts before private-address checks and rejects URL userinfo; its 7 direct unit tests passed against the cached workspace URL library. The shared WebClient validates initial GET/form URLs and each redirect destination before a GET follows it; form POSTs use a no-redirect client. A reqwest DNS resolver filters private, reserved, and non-global DNS answers before returning vetted addresses to the connector; literal IP URLs pass the same check. Both clients disable ambient proxy discovery so proxy-side DNS cannot bypass that resolver; an explicit proxy contract is still needed for deployments that require one. Web search uses WebClient, and result links are filtered through the same public-HTTP policy before being returned as citations. Private custom-endpoint and unsafe-citation tests were added. Browser redirects and page-initiated requests still lack verified network-level controls. The separate `/api/plugins/phoenix.browser.core/v1/navigate` and `/screenshot` stubs return `503 unavailable` without an attached session. | Configure/enable the canonical web and browser toolsets through the operator-controlled runtime configuration; run the checkout's own runtime against redirect refusal and form refusal integration fixtures; verify resolver behavior against rebinding and mixed DNS answers; enforce/verify egress controls for browser subresources; trace browser grants through runtime; configure real search/browser providers; test citations, injection, denial, timeout, and UI results. |
| Code, filesystem, terminal | Partial | Dedicated code-mode, patch, filesystem, shell and execution crates exist. | Prove actual selected workspace/sandbox, approvals, diff visibility, command/test evidence, cancellation, and denied unsafe operations from the UI. |
| Multi-agent / team collaboration | Partial; command enqueues a durable agent batch and chat exposes progress and item results | Chat has coordinator swarms via `SwarmRunBoard` and shows thread batch status and expandable per-item result details through `ThreadBatchRunBoard`; Team Ops also renders the bounded per-item result preview and bounded error text. Batch data uses the existing authenticated thread API. The chat board retains the last known rows on read errors, polls active batches, and ignores responses from a previously selected thread. Focused UI contract tests and TypeScript typecheck pass. `/subagent:spawn` requires thread context and delegates to the owner-scoped batch path; `/subagent:list` scopes managed rows to the caller and includes current-thread batches. | Cargo-verify the command bridge; run it from UI with a configured model; confirm provider-backed child result, denial, cancellation, restart/replay, owner isolation, live runtime updates, edit conflict handling, review and user-approved integration. |
| Durable long-running projects | Partial | Run repositories and event replay, workflows, tasks, goals, swarms and restart recovery paths exist. | Verify the user-facing create/pause/resume/cancel path survives process restart without duplicate side effects. |
| Memory and personalization | Partial | Canonical SurrealDB writes now pass through the owner-scoped `MemorySubstrate`/repository path; service reads project canonical rows, and the memory tools exercise embedded SurrealDB. Focused memory-tool suite passed **9/9** (`cargo test -p phoenix-memory memory_tools::tests:: -- --test-threads=1`). Agentic-memory integration suite passed **18/18** (`cargo test -p phoenix-memory --test e2e_agentic_memory -- --test-threads=1`), covering lifecycle, owner isolation, hybrid recall, working-context roundtrip, forgetting/audit, contradiction handling, consolidation and a multi-turn policy-recall task. Sparse recall now retries bounded individual query terms within the same owner/workspace scope; provenance survives canonical reads and soft forget. This turn fixed a schema mismatch where the canonical writer sent an undeclared `fail_count` field to SCHEMAFULL `memory_item` (the schema uses `failure_count`); both `cargo test -p phoenix-storage-surrealdb --test memory_substrate remember_stamps_the_plan_defaults -- --test-threads=1` and `cargo test -p phoenix-tools --lib memory_tools_round_trip_a_stored_memory -- --test-threads=1` pass. These are storage/tool integration results, not UI/API or production-provider acceptance. | Complete UI/API/runtime memory path evidence; finish capture policy, immutable episodic replay, multi-owner lifecycle scheduling, type-specific retention/forget/export, restart/restore and concurrency gates; evaluate retrieval quality across type-specific query sets and verify migration from existing on-disk data. |
| Graph / code graph / GraphRAG | Partial | Graph engine, code graph and code intelligence crates are present. | Verify canonical storage ownership, graph build/query paths, provenance, bounds, rebuild and cross-owner isolation in a real task. |
| Learning and skill evolution | Partial | Learning/evolution/harness crates are present. `cargo check -p phoenix-evolution` passes against SurrealDB 4 after adding `SurrealValue` decoding for evolution-registry result rows. `cargo test -p phoenix-evolution` passes 129/129 tests, including a persistent SurrealKV experiment close/reopen test and candidate-linked version rollback. `SurrealEngine::shutdown` is called by `phoenix serve` after supervised workers and plugins shut down; `cargo check -p phoenix-cli` passes with this integration. | Prove outcome capture → evaluated proposal → approval → versioned behavior → rollback through the configured runtime/UI; measure quality and safety against fixtures; exercise full service startup/shutdown/restart and verify multi-owner behavior. |
| Always-on, proactive and self-healing | Partial | Scheduler, jobs, proactive and supervisor crates are present; memory lifecycle runner work is active. | Start service mode; induce crash/provider/database faults; verify durable scheduling, safe bounded recovery, readiness UI and operator controls. |
| Business operations and integrations | Unknown end-to-end | Company/work/project/channel and integration crates/routes exist in the workspace. | Inventory each advertised provider and verify a configured test account, grants, approval, confirmed result and disabled/unconfigured UI state. |

Keep this table updated as each runtime path is traced. Promote a capability to verified only after its row's evidence includes the real configured UI path and its relevant failure/recovery cases.

**Local startup verification (2026-11-09 12:54 UTC):** `cargo build -p phoenix-cli` completed successfully. `cargo test -p phoenix-host-composition the_default_composition_mounts_the_mandatory_runtime_services -- --test-threads=1` passed with `TEMP`/`TMP` set to `target/test-tmp` (the default Windows temp location returned `Access is denied` before the test reached its assertions). The test now asserts that the default composition activates exactly one `phoenix.company.workspace` plugin and registers its tool. A duplicate post-composition workspace mount in `phoenix-cli` was removed. `scripts/dev-web.ps1 -SkipBuild` reused the healthy local Phoenix runtime and started Vite; `/api/health` and `/api/ready` returned HTTP 200, `/api/plugins` reported one active workspace plugin, the Vite root returned HTTP 200, and the browser rendered the Phoenix conversation UI. This proves local service/UI startup and the workspace plugin's runtime state only; a model-backed task was not submitted, so task execution and provider-backed acceptance remain unverified.

**UI task acceptance follow-up (2026-11-09 13:06 UTC):** A fresh conversation submitted the prompt `Reply with exactly: PHOENIX_UI_TASK_OK. Do not use tools.` from the checkout's Vite UI. The Vite proxy reached the already-running supervised service at `%APPDATA%\phoenix\bin\phoenix.exe`; the configured OpenRouter-backed model returned the exact response, and owner-scoped thread/run APIs reported the durable completed run with seven ordered events and a terminal completion event. This verifies one UI → API → provider → run-event-store → UI success path against that installed service. It does not verify the checkout's newly built CLI binary or the still-required failure, cancellation, approval, auth/owner-isolation, and restart/replay cases. The run's persisted model-capability event reported `web_search=false` and `web_read=false`, and the live capability panel reported `browser_control.enabled=false`; research/browser work is not enabled in the observed service.

**Browser-unavailable UI follow-up (2026-11-09 13:32 UTC):** The checkout's System control center was loaded through Vite against the live supervised Gateway. The Gateway reported `browser_control.enabled=false`; after entering `https://example.com`, the browser Open button remained disabled and the UI displayed configuration guidance for `tools.browser` and the browser toolset. No navigation request was sent. `pnpm run typecheck` passed and `pnpm run test` passed 3,064/3,064 tests after this UI change. This verifies accurate disabled-state behavior only, not an enabled browser session.

**Web readiness report follow-up (2026-11-09):** The CLI/API feature report now treats the current `tools.web` stack as enabling `web_search`, matching the runtime tool-policy rule while retaining the legacy `tools.web_search` switch. The focused regression test `cargo test -p phoenix-cli the_report_reflects_the_configuration -- --test-threads=1` passed (1/1 in both library and binary targets). This fixes configuration-derived readiness reporting; it does not enable network tools in the installed Gateway or verify a live search invocation.

**Live web capability follow-up (2026-11-09):** `GET /api/features` now measures `web_search.enabled` and `web_read.enabled` from the registered `web_search` and `web_extract` tool specs. The System readiness UI distinguishes full search+read, search-only, disabled search, and an unanswered/missing capability report. Verification: `cargo test -p phoenix-api web_capabilities_are_measured_from_registered_tools -- --test-threads=1` passed (1/1); `node --test src/lib/features-not-reported.test.mjs` passed (12/12); `pnpm run typecheck` passed. No live search was invoked; the installed Gateway remains configured with web tools disabled.

**Web setup guidance follow-up (2026-11-09):** When the live feature endpoint reports search disabled, System readiness now directs the operator to set `tools.web = true`, include `web` in `tools.enabled_toolsets` when toolsets are restricted, and restart the Gateway. The focused UI-state suite passes (12/12) and `pnpm run typecheck` passes. This is guidance only; it does not change local network capability settings.

**Live search invocation follow-up (2026-11-09):** Added an opt-in ignored acceptance test at the Phoenix Web tool adapter. Running `cargo test -p phoenix-web live_search_tool_returns_structured_citable_results -- --ignored --test-threads=1` made a real Wikipedia search and verified non-empty structured citations, HTTPS Wikipedia URLs, provider attribution, and rendered evidence text. The full `cargo test -p phoenix-web -- --test-threads=1` suite passes 93/93 with the live acceptance test correctly excluded by default. This verifies the real WebClient → provider → `search_tool` path; it does not yet verify Gateway tool dispatch, UI task execution, citation rendering, or configured service restart.

**Local runtime observation (2026-11-08):** the frontend was listening at `127.0.0.1:3000`; `GET http://127.0.0.1:8181/api/health` returned HTTP 200 with `{"status":"ok","version":"0.1.0"}`; the Phoenix dashboard showed the Gateway online, but also showed `0/1` model providers healthy, one not probed, and zero eligible providers. `GET /api/models/free/catalog` confirmed the only configured keyless provider is `ollama`, with no discovered models; no local Ollama process or listener on port `11434` was present. Therefore a model-backed UI task was not submitted and task completion is not verified. Browser interaction stopped after the window reported active user input. Start/configure Ollama with an available model (or configure another provider), then probe it and repeat the UI run scenario when the browser is available.

**Follow-up runtime probe (2026-11-08 15:39 UTC):** `GET http://127.0.0.1:8181/api/health` timed out after two seconds. The API was therefore not responsive for UI acceptance at this probe; do not treat the earlier health response as current readiness evidence.

**Follow-up runtime probe (2026-11-08 16:02 UTC):** connection attempts to both `http://127.0.0.1:8181/api/health` and `http://127.0.0.1:3000` were actively refused. Neither the API nor frontend was listening, so UI-to-runtime acceptance could not be run in this environment at this probe.

### 1. UI task-to-result vertical slice

- Submit a small prompt from the UI; authenticate and authorize it; create a durable run with task ID; stream state; cancel it; recover status after restart; render final output and evidence.
- Make errors, approval-needed, timeout, cancellation, budget exhaustion and partial completion visible and actionable.
- **Gate:** a real UI-originated task succeeds and a deliberately failing/cancelled task reports correct terminal state across refresh/restart.

### 1A. Long-running work and real-time team collaboration

- Represent projects, tasks, plans, steps, dependencies, assignments, review requests and artifacts as durable, versioned work objects. Keep a single-agent chat turn distinct from a resumable project run.
- Add task leases, heartbeats, checkpoints, idempotency keys, bounded retries, deadlines, cancellation propagation, pause/resume, recovery after process restart and stale-worker reconciliation. Store events/results through the canonical SurrealDB repositories; do not treat an in-process queue as durable.
- Add multi-agent/team execution through the existing workforce/delegation contracts: shared task board, agent roles, capability/grant boundaries, conflict handling, shared blackboard, handoff, reviewer/approver roles, and a human-readable activity timeline. Prevent duplicate claims with leases and concurrency control.
- Stream task/step/agent status to the UI in real time, persist it for replay, disclose stream degradation, and recover from a missed stream using an authoritative snapshot plus cursor. Use LIVE SELECT only for interactive notification; use durable event storage/changefeeds or catch-up scans for recovery.
- Support collaborative coding as reviewable workspace changes: repository/worktree identity, file ownership or conflict policy, patch/diff review, branch/worktree isolation where available, command/test evidence, and explicit merge approval. Do not let concurrent agents silently overwrite each other.
- **Gate:** launch a multi-step coding project from the UI, delegate independent tasks to at least two workers, observe live progress, interrupt and restart Phoenix, resume without duplicate side effects, resolve a conflicting edit, inspect the final diff/evidence, and approve or reject integration.

### 2. Reliable agent core

- Validate model selection, context assembly, tool schemas, tool-call parsing, bounded outputs, retry policy, stop conditions and run budgets.
- Add plans with explicit steps, dependencies, success criteria, evidence and user checkpoints; reconcile plan against actual run events.
- **Gate:** deterministic task fixtures cover success, malformed model/tool output, tool failure, timeout, cancellation, approval denial, and restart recovery.

### 2A. Tool and environment capability platform

- Inventory every existing tool and provider from UI to host grant to runtime invocation. Normalize schemas, identity, version, readiness, timeout, output-size limit, cancellation, audit evidence, error taxonomy and safe retry behavior through provider-neutral contracts.
- Deliver tools in usable groups: web search and page reading; controlled browser navigation/interactions; repository/file read and edit; shell/build/test through governed execution; document parsing; code search/index; HTTP/API connectors; Git operations; schedule/task/project operations; and optional email/chat/CRM/deployment providers. Add multimodal input/output only through configured, consent-aware providers.
- Make browser and web research robust: source URL/title/access time, redirects, page limits, content extraction, citation links, domain/egress controls, prompt-injection isolation, downloads disabled unless explicitly granted, and reproducible result records. Browser state and authenticated sessions must be isolated and secret-backed.
- Show tool availability and setup state in UI. The model may request tools, but only the host can authorize execution. Risk tiers must cover read-only, local mutation, network access, credentials, communications, spend, publishing and deployment.
- **Gate:** each advertised tool has a real invocation path, schema validation, denial/approval case, timeout/cancel case, bounded output, durable evidence, readiness state and UI rendering. Run a source-cited research task and an approved code-edit/build/test task end-to-end.

### 3. Basic work capabilities

- Web search and page retrieval with source URLs, timestamps, bounded content, egress policy and citation preservation.
- Code reading/editing and command execution through the governed workspace/sandbox path; show diffs and command results; require approval for risky actions.
- File/document ingestion with size/type limits, redaction, provenance and owner-scoped storage.
- **Gate:** UI task performs search and summarizes cited sources; code task creates a reviewable diff and verifies only the requested checks; unsafe network/process actions are denied or approved.

### 4. Memory and personalization

- Follow [the full agentic memory plan](AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md): canonical SurrealDB record ownership, core memory types, scoped hybrid/graph retrieval, provenance, temporal revision, forgetting and lifecycle.
- Wire capture and recall into actual turn paths; expose inspect/forget/export and consent controls; distinguish evidence, confidence, relevance and model knowledge.
- **Gate:** task-relevant memory survives restart, is cited in context, can be corrected/forgotten, respects owner scope, and cannot inject executable instructions.

### 4A. Learning and knowledge-graph engineering

- Treat learning as a measured pipeline: capture outcome/feedback → retain source provenance → derive a candidate rule/skill/retrieval-weight adjustment → evaluate against held-out tasks and safety cases → present a versioned proposal → approve, deploy, monitor and roll back. Never silently rewrite executable skills, system policies or model weights.
- Build code/workspace graphs from repository revisions: files, symbols, tests, dependencies, API contracts, decisions and ownership, all tied to commit/revision and file-span provenance. Indexes are rebuildable; the checkout remains the source of truth.
- Build general entity/fact/event graphs in the canonical memory substrate with typed, temporal and provenance-bearing edges. Add entity resolution, contradiction handling, bounded multi-hop GraphRAG, path citations, graph health/rebuild, and strict owner/workspace/tenant partitions. Avoid duplicate graph stores.
- Make feedback distinguish relevance, factual correctness, task success and user preference. Apply bounded ranking adjustments only; prevent one mistaken user correction or poisoned page from globally changing trusted memory or tool behavior.
- **Gate:** a task outcome creates an inspectable learning proposal; automated evaluation catches a deliberately bad proposal; approval applies a versioned change; rollback restores the prior behavior; graph answers cite source nodes/edges and cannot cross ownership boundaries.

### 5. Multi-step workflows and delegation

- Compose scheduler, workflow engine, goals, task queues, subagents/workforce and review into durable bounded runs.
- Use leases, idempotency keys, checkpoints, concurrency limits, cancellation propagation, deadlines and maximum cost/steps.
- Require human review for external side effects and privileged actions; record who approved what and the resulting evidence.
- **Gate:** a multi-step project workflow resumes after process restart without duplicate side effects and reports each step's evidence and terminal state.

### 5A. Always-on operations, proactive work and self-healing

- Add an explicit operator-controlled service mode: startup policy, foreground/background operation, health/readiness, graceful shutdown, restart policy, update/migration checks and a dashboard showing active tasks, workers, queues, providers and degraded features. Keep default network binding local unless configured otherwise.
- Add schedules, reminders, event triggers, routines and watch rules as durable prospective tasks with owner, scope, source, expiry, deduplication key, next-run time, last result and pause/disable controls. Show why a suggestion fired and let the user inspect/edit it.
- Add proactive suggestions in stages: detect a useful condition → explain evidence and proposed action → ask approval. Autonomous execution is limited to explicitly configured low-risk policies; external side effects continue through approval and audit controls.
- Self-healing covers detection and bounded recovery of Phoenix-owned failures: restart a supervised worker, reconnect a provider, rebuild a derived index, retry an idempotent job, or restore a checkpoint. It must not edit its own binary/config/policies or disable security controls. Surface attempts, outcomes and escalation to the user.
- Add watchdogs for stuck leases, queue backpressure, provider degradation, database health, scheduler lag, disk/storage limits and repeated failures. Use circuit breakers, jittered retries, dead-letter inspection, operator controls and audit trails.
- **Gate:** run Phoenix in service mode through a controlled crash/provider outage/database restart; recover only idempotent work, preserve task state, avoid duplicate external effects, expose degraded readiness and allow an operator to pause/retry/disable a routine.

### 6. Business operations / “company” workflows

- Provide templates for market research, product/operations planning, project/task setup, report drafting, support triage and metrics review.
- Connect optional CRM, communication, issue tracking, finance or deployment providers through separate scoped plugins with explicit grants and approval policies.
- Keep proposals and drafts distinct from external actions; add spend, recipient, publishing, deployment and regulated-action limits.
- **Gate:** run a sample company workflow entirely in a sandbox/draft mode, then validate each real integration independently with a test account and explicit approval.

### 6A. Integrations and capability completeness

- Maintain a provider catalog for model inference, embeddings/reranking, search, browser, code hosting, issue tracking, documents, communications, calendar, CRM, analytics and deployment. Each provider has a canonical plugin identity, config version, secret-store references, declared contracts/grants, readiness diagnostics, rate/error handling and teardown.
- Add contract conformance tests and provider replacement tests so Phoenix can swap a provider without changing agent/business logic. Keep optional plugins disabled cleanly and expose missing configuration in the UI.
- Separate draft generation from sending, publishing, spending, account changes, data deletion and deployment. Require scoped credentials, clear previews, approval identity, idempotency and post-action provider confirmation.
- **Gate:** every integration advertised in the UI is configured and exercised with a test account; otherwise its UI state says disabled/unconfigured with actionable setup. No success is shown until the provider confirms the action.

### 7. Multimodal, proactive and advanced cognition

- Add speech, image/video/document understanding, sensory retention and consent; promote only supported facts into durable memory.
- Add prospective reminders, routines, reflection, graph retrieval, outcome learning and proactive suggestions with user-configurable controls.
- Keep model-generated strategies and skills as evaluated, reversible proposals; no unattended self-granting or policy changes.
- **Gate:** every capability has capture/read/delete semantics, provenance and budget controls; proactive actions are suggestions unless separately authorized.

### 8. Qualification and release

- Run feature-specific UI/API/runtime acceptance scenarios against real configured providers and embedded SurrealKV. Exercise fresh install, upgrade, restart, backup/restore, failure recovery, owner isolation and cancellation.
- Evaluate task quality with versioned datasets, source correctness, code-change quality, tool success, latency, token/cost, safety and recovery metrics.
- Run relevant architecture guards and targeted Rust/frontend checks. Fix failures and regressions before marking a milestone complete.
- **Gate:** acceptance matrix shows each advertised capability is enabled, reachable, tested, observable, permission-bounded and has known limits documented.

### 9. Complete-product acceptance matrix

- Cover at minimum: task intake, plans, model/provider routing, tool calling, search/citations, browser, code workspace, shell approvals, files/documents, durable runs, streams/replay, cancellation, restart, multiple workers, collaboration conflicts, memory types and forgetting, graph retrieval, learning proposal/evaluation/rollback, routines, proactive approvals, self-healing, plugins/readiness, backup/restore, auth/owner isolation, accessibility and UI failure states.
- For each capability record success, invalid input, provider unavailable, permission denied, timeout, cancellation, process restart, duplicate delivery, cross-owner access attempt and recovery. Add UI/API/runtime/database evidence; use real configured providers for claims that depend on them.
- **Gate:** no advertised feature remains “unknown”; all enabled features pass their declared scenarios. Disabled integrations are clearly unavailable. Publish a residual-gap list for capabilities requiring external accounts, hardware or legal/operator decisions.

## Working cadence

Deliver milestones in order, but keep the end-state intact. For every feature: inspect → trace runtime → implement the smallest complete vertical slice → run targeted verification → exercise the real path → fix failures → update the matrix and docs. Stop advertising any capability whose evidence is missing; keep the work active until the requested end-state and all material gates are met.

## Copy-paste goal prompt

```text
Make this Phoenix checkout a real, dependable AI agent that can accept work from the UI and complete tasks from basic web research and code changes through durable multi-step projects and explicitly authorized business workflows.

Work from the current checkout and read AGENTS.md, docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md, HANDOFF_TO_NEXT_AGENT.md, Cargo manifests and the relevant frontend scripts before changing code. Use docs/PHOENIX_REAL_AGENT_ROADMAP.md and docs/AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md as required end-state plans. Do not reduce the scope to a demo or a plan-only response.

Implement one complete vertical slice at a time, starting with the UI-to-durable-run-to-result path, then reliable agent execution, web search with citations, governed code/file work, memory capture/retrieval, resumable workflows/delegation, configured business integrations, and advanced multimodal/proactive features. Inspect current runtime wiring and fix bugs encountered. A manifest, route, plugin registry row, mock, compile, or green test alone does not prove a feature works.

Preserve Phoenix architecture: one canonical plugin identity and lifecycle per independently configurable capability; provider-neutral contracts; host-enforced authentication, authorization, approvals, sandbox, budgets, cancellation and bounded output; SurrealDB as the sole durable source with centralized schemas and owner-scoped repositories; no hidden parallel stores. Keep external actions draft-only or approval-gated unless explicit policy authorizes them. Never claim legal, financial, publishing, messaging, deployment or other consequential actions happened unless the configured provider actually confirms them.

For every slice, trace UI → API → runtime/plugin → tool/provider → durable state → UI result. Add or repair implementation and appropriate verification for success, errors, denial, cancellation, restart/replay, owner isolation and frontend unavailable/degraded states. Run focused checks and end-to-end scenarios relevant to the slice; record exact commands and outcomes. Do not weaken tests. Update the implementation/gap matrix with evidence and remaining work after each slice.

Continue autonomously across milestones until every advertised feature has an evidence-backed end-to-end acceptance result, safety and recovery gates pass, and all required docs are current. The project scope is not constrained by schedule or budget, but each runtime operation must remain bounded and configurable. If a real dependency or user decision blocks a slice, continue independent work, identify the exact blocker and keep the overall goal active. Do not mark the goal complete while any required capability, verification or material gap remains.
```
