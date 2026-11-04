# Alpha feature parity

This ledger maps every capability in Alpha's own feature list
(`FEATURES_LIST.md`, taken from the Alpha checkout at `C:\Users\PREM KUMAR\Videos\alpha`,
commit `7eef241`) onto Phoenix. It is the working checklist for the port: a feature is only
`IMPLEMENTED` when the code path exists, is exercised by a test, and is reachable from the
operator surface. `PARTIAL` means a real path exists but the behaviour is narrower than
Alpha's. `NOT_STARTED` means Phoenix has no equivalent. `EXCLUDED` means the capability was
deliberately left out and the reason is recorded.

Nothing here is a claim that Phoenix equals Alpha. The higher-level view is in
[`FEATURE_PARITY_MATRIX.md`](FEATURE_PARITY_MATRIX.md); the Codex parity program, which
covers a different upstream, is in [`CODEX_PARITY_PROGRAM.md`](CODEX_PARITY_PROGRAM.md).

**Reading the evidence column.** `crates/...` names the file that owns the behaviour. A
feature that only exists in a test or a migration is not evidence of a working capability.

---

## 1. Autonomous deep research & knowledge synthesis

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| 5-pass search pipeline | IMPLEMENTED | `crates/plugins/learning/phoenix-research/src/lib.rs` runs discovery, specific evidence, adversarial contradiction, fact verification and synthesis as bounded stages. |
| Targeted knowledge-gap filling | IMPLEMENTED | `phoenix-research` names the gap kinds (`missing_metric`, `missing_benchmark`, `missing_trade_off`, `unresolved_contradiction`, `unsupported_claim`) and runs at most one bounded follow-up stage. |
| Adversarial source juxtaposition | PARTIAL | The pipeline runs a dedicated contradiction stage and keeps contradicting sources; it does not yet pair them into explicit supporting/falsifying pairs. |
| Explicit citation contract | IMPLEMENTED | `Citation` anchors are deterministic (`S1`, `S2`, …) and every source carries `verified`/`unsupported`/`unverified`/`not_checked`; an anchor that no source carries is dropped and the claim is reported as unsupported. |
| `deep_research` tool | IMPLEMENTED | `crates/plugins/tools/phoenix-tools/src/deep_research.rs`; opt-in through `[tools] deep_research`, writes the report under `.phoenix/outputs/<thread>/`. |
| AgentEye live-source plane | IMPLEMENTED | `crates/hosts/phoenix-web` is the plane: 24 keyless backends (a community index, the encyclopaedia, the code hosts, the paper archives, the news feeds, the search engines' machine formats) behind one search chain, a page reader, a bounded crawler, `robots.txt` and sitemap handling, the Internet Archive and the Common Crawl, and a local headless browser. `crates/hosts/phoenix-web/src/providers.rs` is the curated catalogue; every entry is free and none needs a key. `crates/plugins/tools/phoenix-tools/src/agent_eye.rs` carries the curated multi-provider catalogue over eight domains, each source a named function row; `plan()` turns a query into a bounded fan-out whose every target passes the allowlist, and `fetch_refusal` names why a private, loopback, link-local, metadata or non-web fetch is refused. `POST /api/live-sources/plan` serves the plan. |
| Research reads the pages it cites | IMPLEMENTED | `phoenix-research` gained a `Reader` trait: the pipeline opens each source before it checks a claim against it, and a source that could not be read stays in the report marked `not read` rather than being treated as evidence. |
| `deep-research` subagent preset | PARTIAL | The preset exists with its citation guidelines and 150-step budget (`crates/plugins/agents/phoenix-agent/src/presets.rs`, `GET /api/presets`). AgentRunner now applies the preset's token/cost/step/tool/time limits by intersecting them with host and bot limits, and configured `agent.max_steps` can be raised to 150 (hard maximum 200). A host ceiling below 150 remains authoritative. Source tests are written but not run; runtime parity remains unverified. |

## 2. Swarm orchestration & multi-agent workforce

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Bot roster & SOUL protocol | IMPLEMENTED | `crates/phoenix-storage/src/workforce.rs`, `/api/bots`, `crates/plugins/delegation/phoenix-orchestrator` — bot profiles, isolated prompts, per-bot inboxes. |
| Transactional bot forge | PARTIAL | Bot creation and lifecycle are transactional; the forge's smoke-test-before-alive step and rollback-on-failure are not. |
| Work journal & blocker roll-up | PARTIAL | `crates/plugins/tools/phoenix-tools/src/bot_work_journal.rs` provides the first-party `bot_work_journal` tool. Owner-scoped entries are stored in the SurrealDB capability ledger with append events, secret/private-reasoning rejection, stable call identity, blocker aging, matching-completion closure, and offset/limit roll-up paging. Runtime verification is pending; each roll-up scans at most 500 journal records and reports when that bound is reached. Alpha file journals are not automatically imported. |
| Multi-agent group chat tool | PARTIAL | `crates/plugins/tools/phoenix-tools/src/group_chat.rs` adds a first-party `group_chat` tool over the canonical group graph: owner-scoped list/create, message send/history, five persisted speaker modes, proposal/cast/tally voting, advisory claims, write-set declarations, and room status. Messages use group transcripts, votes/audit use append-only group events, claims use group claim records, and mode/member configuration uses the existing group policy JSON. Runtime verification is pending. Alpha notifications, automatic speaker execution/wakeup, quorum thresholds beyond the tally result, lease expiry/recovery, atomic multi-claim declaration, and legacy room import are not yet implemented. Existing groups with no owner are intentionally not exposed to this owner-scoped agent tool. |
| Secret-scanned bot templates | IMPLEMENTED | `GET /api/bots/{id}/template` and `POST /api/bots/template/import` move a bot as a `.alphabot.json` template through a scanner at both doors. The scanner names the field and the kind of secret, never the value. |
| Bot Forge Doctor | IMPLEMENTED | `GET /api/bots/doctor` reads the roster and reports the open blockers, the over-frequent routines, the shell-capable bots on a host that does not enforce a sandbox, the bots with no journal and the unusable sandbox backend. Every finding names the bot and the rule that produced it. |
| Bot mode DMs | IMPLEMENTED | `POST /api/bots/{name}/dm` with server-side attribution. |
| Structured task handoff | PARTIAL | `POST /api/bots/handoff` accepts Alpha's task package, validates sender/recipient profiles and dispatchable recipient state, wakes a sleeping recipient through the owner-scoped bot repository with an atomic lifecycle event, and persists an owner-scoped SurrealDB record with an atomic handoff journal event. Legacy Phoenix `from`/`to` payloads remain accepted. Alpha's matching route also returns an accepted package rather than starting a child run; source parity still needs integration verification. |
| Work discovery matching | PARTIAL | `POST /api/bots/work-discovery/match` now ranks active and sleeping profiles using Alpha's department, keyword, required-skill, and reputation weighting and emits match reasons plus Alpha response fields. Phoenix's prior `capability` input and `data` response alias remain supported. Profiles lack a typed reputation/responsibility schema, so those values are read only when present in metadata; the path is source-only and unverified. |
| Per-bot model configuration | IMPLEMENTED | `bots.model_config`; the assigned bot selects the execution-time model. |
| Multi-agent group chat & swarms | PARTIAL | Swarms, groups and the board exist; a single chat room where bots challenge assumptions and produce one deliverable is not ported. |
| Swarm v2 DAG runtime | PARTIAL | Persisted task DAG, leases, checkpoints and restart recovery exist. Alpha-shaped creation now persists explicit `items` as a Phoenix task graph; `map_reduce` adds a dependent synthesis task and `scatter_gather` a gather node, while `hierarchical` builds Alpha's leader-sequenced pipeline structurally (leader task, items, integration) for the existing task worker. Alpha's supervisor tick is ported: `POST /api/swarms/{id}/step` runs lease recovery, the `max_consecutive_failures` budget gate with live-task cancellation, the advisory straggler report (2.5× the larger of the measured mean and the declared 15 s default, with speculative-backup racing disclosed as unavailable), deterministic auto-replan through durable `Repair: …` task rows with dependent redirects and a checkpoint-stream audit, blocked-dependency detection, terminal aggregation into completed/failed/partial_success, and the ready queue. `POST /api/swarms/supervise` sweeps all running swarms once; there is no internal background loop, so continuity requires scheduling that endpoint. `/expand` and `/replan` perform Alpha's validated mid-flight expansion with whole-candidate in-memory validation, a task-count revision fence, max_tasks enforcement, cycle rejection, aggregator coupling, and incremental installs. `auto_replan` and its `max_replans`/`max_consecutive_failures` limits persist in the goal's plan document. Ordered JSONL audit events, idempotent creation, retry backoff, atomic goal/plan/swarm creation and Alpha's speculative-backup racing remain unported. |
| Automatic topology selection | PARTIAL | `POST /api/swarms/evaluate` ports Alpha's deterministic pre-plan estimate for batch items, coding, research and numeric batch goals. Alpha's structural topology router is ported deterministically into `phoenix-orchestrator::topology` (Kahn width/depth, coupling, weak components, chain ratio, the same ordered rules, and refusals for sub-minimal and cyclic graphs); `auto` creation with supplied items runs it over the candidate graph and discloses the route in the plan and response, and `scatter_gather`/`hierarchical` are accepted with explicit graph shapes. Planner-based task decomposition, the semantic overrides (debate, ensemble, worktree), `read_fanout` and `critical_path_split` remain unported and fail explicitly. Its cost projection is a labelled static heuristic and does not estimate tokens or tool calls. |
| Deliberation & failure telemetry | PARTIAL | Telemetry is recorded per attempt; the early-stopping deliberation test is not. |
| Bounded execution | IMPLEMENTED | Token, cost, step, tool-call and wall-clock budgets, plus pause/resume/cancel. |
| Pre-run swarm projection | IMPLEMENTED | `GET /api/goals/{id}/projection` measures the plan before it runs: the depth, the width, the critical path, the steps and the speedup, with no model call. |
| Specification lint before registration | IMPLEMENTED | The lint refuses a plan with an empty directive or a task that produces an artifact without acceptance criteria, and warns about a vague, duplicated or stale directive. `[security] plan_lint = "refuse"` makes the refusal the default; the default is `warn`, which reports the findings with the swarm. |
| Model-use transparency | PARTIAL | Requested override and recorded model label are both stored; the separation is not surfaced in Team Ops. |
| Measured swarm execution signals | PARTIAL | Peak overlap and result share are derivable from the persisted report; they are not surfaced. |
| Typed communication & consensus | PARTIAL | The blackboard, evidence-backed votes and acceptance verification exist in the group/board surfaces; leader election is not. |
| Swarm acceptance in Team Ops | PARTIAL | Acceptance verdicts are persisted; completed-without-criteria is not labelled unverified. |
| Opt-in rubric acceptance judge | IMPLEMENTED | POST /api/quality/rubric judges a result against a weighted rubric using the same trusted evidence records the acceptance contract reads, never the model's narrative. A criterion with no record, or with more than one, stays unproven, and an unproven required criterion keeps the rubric from passing. Without a rubric nothing is judged and nothing passes. |
| Opt-in model decomposition | PARTIAL | `POST /api/goals/{id}/plan/generate` asks the model for a plan; the decomposition mode switch is not. |
| Specialist report citation audit | IMPLEMENTED | POST /api/quality/citations cross-checks the receipts a report cites against the calls that were recorded and names the receipts that were never recorded. |
| Deterministic claim grounding | IMPLEMENTED | `POST /api/quality/grounding` re-checks the claims of a worker's result against the workspace: a claim that names a file is checked, a claim that names only a number is reported as uncheckable, and nothing is called grounded that was not checked. |
| Swarm operations surface | PARTIAL | Claims, leases, events, messages, progress and kill switch are exposed; the supervisor tick (`step`), the bounded sweep (`supervise`) and validated mid-flight expansions (`expand`/`replan`) are now real against the durable goal/task graph. Plan revisions remain a planning-state review flow; mid-flight plan-document rewrites are not available (Phoenix's atomic plan application refuses once tasks exist), so expansions persist through task rows and the checkpoint stream. |
| Multi-agent run controls | PARTIAL | Delegation depth and concurrency are configurable; the per-run chat opt-in is not. |
| Live subagent progress cards | PARTIAL | Child runs and their progress are persisted and readable; the live card rendering is not. |
| Live collaborative Kanban | IMPLEMENTED | The board (`crates/phoenix-storage/src/board.rs`, `phoenix board`) is the shared card surface. |
| Agent-to-Agent (A2A) messaging | PARTIAL | `crates/plugins/protocols/phoenix-a2a` and the durable inbox exist; the real peer transport is not. |
| Project workforce layer | PARTIAL | Projects, membership, locks and presence exist (`routes/projects.rs`); constitutions and ADR memory are not. |

## 3. Continuous execution harness, planners & loops

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Autonomous one-prompt planner | PARTIAL | `POST /api/goals/{id}/plan/generate` proposes a plan; it is not a general planner for any prompt. |
| Lifecycle directives | IMPLEMENTED | The turn's intent is evaluated once, at the top of the turn, and the rest of the turn acts on that answer. POST /api/lifecycle/intent shows the evaluation: a turn that asks for a check dispatches a verification, and a turn that merely mentions one does not. The evaluation is recorded on the run as lifecycle.directive so nothing later re-evaluates it and disagrees. |
| 8-dimension plan mode | IMPLEMENTED | POST /api/quality/plan reads the plan against the eight dimensions — clarity, safety, feasibility, reversibility, resource intensity, architectural impact, empirical evidence and mission alignment — and names what it saw. A dimension that is missing keeps the plan from being ready. |
| Mission hierarchy & work-queue DAG | PARTIAL | Goals, tasks and dependency edges exist; the macro hierarchy is not. |
| Continuous goal engine & integrity gate | PARTIAL | A goal's state and acceptance are persisted; the integrity gate is not. |
| Run acceptance evidence | PARTIAL | The review queue records an operator verdict and a reason; measured file readback, artifact digests and test results are not attached. |
| Ralph loop | IMPLEMENTED | phoenix_orchestrator::repair::run_loop runs the tests, reads the failure, proposes a fix and runs the tests again, bounded by an iteration budget. It never proposes a fix that routes around a containment boundary: a sandbox refusal, a missing credential and an unknown cause are handed over rather than retried with a cleverer command. |
| Boulder checkpointing & safe durable replay | PARTIAL | Runs are recovered at startup and the worktree command isolates work; multi-session snapshots and crash-resume are not. |
| Effect journal & reconciliation console | IMPLEMENTED | crates/phoenix-storage/src/effects.rs records every call that can change something outside the process before it runs, accounts for it when it returns, and marks it unknown when the process died in between. GET /api/side-effects, GET /api/side-effects/summary and POST /api/side-effects/{id}/reconcile expose the journal, and phoenix effects {list,reconcile} drives it. Only a digest of the arguments is stored. |
| Mod kernel console | IMPLEMENTED | GET /api/mods reads the ordered policy chain end to end: the chain and the mods that contributed it, the durable hold queue, and the audit ledger. POST /api/mods/preview shows what the chain would decide about a command and the trace of every rule it read, without applying anything. |
| Multimodal | PARTIAL | `view_image` and image attachments exist; the T1→T2→T3 capability routing does not. |
| Subagents | PARTIAL | `delegate_to_*`, `spawn_subagent_to_*`, `list_subagents` and `collect_subagent` exist with a depth cap; the durable batch API runs bounded child runs, supports owner-scoped named bot profiles with model/budget/identity/toolset specialization, preserves sleeping-profile lifecycle transitions, admits work through an unfinished-item window, and periodically recovers active batches across process restarts from SurrealDB. Stale leases with no durable child-run record requeue up to configurable `delegation.batch_max_attempts` (default 3, range 1–10), preserving each attempt in the record and journal; once exhausted, the item is failed with its history retained. Existing run records are reconciled rather than relaunched. The cross-owner recovery scan is internal-only, paginated, owner-re-scoped before work, and uses a reversible additive index migration. The first-party `batch_task` tool submits through the same durable path using authenticated run/call identity. Batch item keys and acceptance criteria persist; supported exact-text and non-empty artifact checks now use correlated successful filesystem-tool events and run messages. Unsupported criteria and Alpha's constrained automatic-test receipt remain unverified. Source tests are authored but not compiled or executed. |
| File uploads | PARTIAL | The API accepts uploads into thread-scoped paths; the all-or-nothing staging with `.upload-*.part` and sandbox sync is not. |
| Thread management | IMPLEMENTED | Branch, fork, resume, review, archive, unarchive, delete and owner isolation. |
| Peer network | PARTIAL, source-only | `crates/phoenix-storage/src/peers.rs`, `routes/peers.rs`, and `routes/parity/peer_network.rs` provide installation identity, Alpha-shaped pairing/card routes, SurrealDB invite acceptance and bearer digests, authenticated HTTP/WebSocket ingress, outbound HTTP with WebSocket fallback, owner-scoped conversation/message records, and bounded durable pairing throttling. New SurrealDB outbound bearers are AES-256-GCM encrypted with owner/peer-bound AAD using `PHOENIX_CREDENTIAL_KEY`; legacy plaintext bearer rows are upgraded conditionally when the key is present. Peer ingress and background discovery are explicitly opt-in through `peer_network.enabled` (false by default). GitHub Agent Card publishing and bounded card ingestion use `[peer_network.github]`; on-demand UDP discovery and a lifecycle-managed UDP responder validate and persist bounded public cards. A second opt-in DNS-SD adapter publishes and browses Alpha-compatible `_alpha._tcp.local.` records when `peer_network.mdns_enabled` is true, validates TXT identity/protocol fields and resolved IPv4 endpoints, and reuses the same sanitized SurrealDB discovery persistence path. Alpha-format invite minting/redemption and a monotonic SurrealDB epoch watermark are now implemented in source. An opt-in dispatch path is drafted for paired, enabled peers and actionable messages, with a bounded admission counter, stable peer thread/run IDs, and remote text framed as data. This source has not been compiled or exercised; mDNS interoperability, invite replay concurrency and recovery, peer dispatch idempotency and run recovery need verification before the behavior is considered complete. Card signing and complete conversion of legacy bearer rows remain incomplete. |
| Plan mode | IMPLEMENTED | The `update_plan` tool keeps the plan visible to the model and the operator. |
| Scheduled tasks | PARTIAL | `ThreadScheduledTaskRow` and the cron surface exist; the pre-flight wake gate, incident tracking and auto-pause do not. |
| Side effects | IMPLEMENTED | See the effect journal above: the pending effects of a recovered run are marked unknown and wait for a human verdict. |
| System monitor | IMPLEMENTED | `GET /api/system/vitals`, `/capabilities`, `/history`, `/alerts`, `/processes`, `/network/interfaces`. |
| War rooms | IMPLEMENTED | POST /api/war-rooms opens a staged group deliberation with a quorum policy (any, majority, supermajority, all); contributions are recorded in rounds and the room closes when the quorum is met. The tally is read from what was recorded. |
| Teams | PARTIAL | Groups and swarms cover most of it; a team operations surface is not ported. |
| Companies | IMPLEMENTED | `crates/phoenix-storage/src/companies.rs` and `routes/company.rs` carry companies with slug and charter, departments, a roster over real bot profiles, and figures. Every figure records its `actual`/`budgeted`/`projected`/`quote` basis; an unparsed basis is refused with a 400, and a read that did not name a basis reports that it mixed bases instead of pretending one basis. |
| Skills workshop | PARTIAL | The skill library, `skill_manage`, proposals and the curator exist; the static scan and the admin approve gate for the workshop are not. |
| Subagent batches | IMPLEMENTED | See section 14. |
| Input polish | IMPLEMENTED | `POST /api/input-polish`. |
| Suggestions | IMPLEMENTED | `GET /api/suggestions/config` and the follow-up suggestion surface. |
| Ops integration | IMPLEMENTED | `/api/ops/{status,version,runtime,readiness,metrics,resources,advice,network}`. |
| Deliveries | IMPLEMENTED | See section 14. |
| GitHub webhooks | IMPLEMENTED | POST /api/webhooks/github verifies the payload with the configured shared secret (HMAC-SHA256, constant-time comparison) before reading it, narrows the event to the configured list, and durably admits work through the normal run lifecycle. GitHub's delivery UUID provides stable thread/run IDs for retry deduplication; capacity exhaustion returns 429 with Retry-After. The endpoint is closed while no secret is configured. Source changes are not yet compiled or exercised. |
| MCP tasks | PARTIAL | Phoenix has a SurrealDB-backed lease-based task repository, configured ordinary-MCP submit/status/cancel drivers, hosted poll/cancel workers, owner-scoped list/detail/cancel routes, bounded result fields, and terminal notifications. The Alpha-configurable `tracking_degraded_after_errors` threshold is now configurable in Phoenix too. Keep parity PARTIAL until the end-to-end runtime and frontend contract are verified; no MCP task UI consumer was found in the current frontend source. |
| Agent messages | IMPLEMENTED | `message_agent`, `agent_inbox`, `acknowledge_agent_message` and the durable inbox. |
| Assistants compat | PARTIAL | /v1/assistants, /v1/threads, their messages and their runs are served over bots, threads, messages and runs (crates/phoenix-storage/src/assistants.rs, routes/assistants.rs): an assistant is a bot profile, and a run's status is read from the native row at read time, so there is no second clock. Run execution stays with the pipeline's own queue; the compat surface does not force an execution it cannot honestly perform. |
| Goal contracts | IMPLEMENTED | POST /api/goals/{id}/contract writes the criteria a goal must meet and how each one is verified; GET /api/goals/{id}/contract reads them back with the integrity check. |
| Goal integrity | IMPLEMENTED | The integrity check reads the contract and the task results and names the criteria that are backed by evidence, the ones that are not and the tasks that carry no result. Completing a goal reports the check instead of closing quietly. |
| Group coordination | IMPLEMENTED IN SOURCE, UNVERIFIED | `routes/group_coordination.rs` serves Alpha's five-route contract: `GET /api/groups/{name}/coordination` (activity, claims, conflicts), claim take/renew, release, reclaim, and `POST /api/groups/{name}/reconcile`. Claims are owner-scoped SurrealDB capability-ledger records with a per-claim journal; roster, presence and the room event journal use the group repository. Activity and health stay two axes. `crashed` comes only from a recorded presence status, so a silent bot reads `unknown`; `reclaim` requires an orphaned claim *and* a crashed holder (a restarted holder may reclaim its own claim, and reclaiming clears the orphan bookkeeping while keeping the `reclaims` history); `reconcile` orphans a crashed holder's claims, journals them, posts one announcement, and reports Alpha's `process_gone` key as always empty because Phoenix has no process-liveness evidence. Release accepts the holder, `supervisor`, or `operator` from any recorded state, matching Alpha's store and the frontend's `supervisor` default. Claim subjects are normalised for path kinds before storage; Alpha's flood ceilings (400 live claims per room, 25 per holder) gate the create path over the newest 500 ledger records; a renewal targets only a live claim with the same holder, kind and subject; conflicts are computed pairwise with directory coverage, exactly like Alpha's `detect_soft_conflicts`. Two recorded differences: holder names keep Phoenix's case-preserving bot identity (Alpha lower-cases), and claim-sourced activity evidence reports `evidence.source = "claim"`, outside Alpha's five-source vocabulary, because no run-store read feeds this board. Gaps: no inherited/rule-matched effective membership, no TTL sweeper, and the read pages the newest 500 owner records before filtering to the room, which also makes the flood gate best-effort. Not compiled or exercised. |
| Jobs | IMPLEMENTED | GET/POST /api/contracts/jobs and PATCH /api/contracts/jobs/{id} track the long-running work a run hands off, independently of the run itself. `/api/jobs` is the separate scheduled-job surface (`phoenix jobs`). |
| Features | IMPLEMENTED | `phoenix features` reports the configuration-driven capability state. |
| Predictive RSI | IMPLEMENTED | GET /api/intelligence/forecast gives the advisory probability that the next run succeeds, read from the runs that finished. GET /api/intelligence/calibration reports the Brier score, the calibration error and the coverage of the forecasts that were recorded and checked. |
| Capabilities | IMPLEMENTED | The capability mesh (`routes/capability_mesh.rs`, `phoenix-storage/src/capability.rs`) records evidence-backed capabilities. |
| Sentinel repair loop | IMPLEMENTED | When the repair loop is bounded out or the failure is one no automatic fix is known for, the work is handed to a human rather than dropped. GET /api/repair/handoffs is the queue, POST /api/repair/handoffs/{id}/resolve closes one, and every attempt is recorded with the class it was given. |
| Kibitzer metacognitive supervision | IMPLEMENTED | GET /api/runs/{id}/supervision reads the run's own event stream and names the loops, the thrashing and the drift, with the rule that produced each finding. The supervisor reports; it never stops a run. |
| Dynamic workflow plane | PARTIAL | The workflow surface (`routes/workflows.rs`) and the task DAG exist; intent perception, typed graph patches and saga compensation do not. |
| Workflow fork, dry run & templates | PARTIAL | Threads fork; a side-effect-free dry run and the `draft → verified → promoted` template gate do not. |
| Execution modes | IMPLEMENTED | Seven paradigms are declared and reported by GET /api/ops/execution-modes: interactive, non-interactive, autonomous, workflow, swarm, background and review. |
| Failure classification | IMPLEMENTED | Nineteen `NodeFailureClass` values, each with the rule that produced it, stored on the run next to the message. `phoenix failures` and `GET /api/failures/taxonomy` publish the taxonomy; a failure that matches no rule is `unknown`. |
| Company OS | IMPLEMENTED | See Companies. |
| Autonomous AI Software Enterprise | IMPLEMENTED | `crates/plugins/delegation/phoenix-orchestrator/src/enterprise.rs` carries the C-Suite hierarchy (and `hierarchy_sane()` that checks it), the mission DAG with cycle refusal (a cycle is a deadlock, so the plan is refused, never run), RFC verdicts by counting, blackboard consensus by distinct author, the token treasury with its window and breaker, and multi-sig release attestation. `/api/enterprise/*` serves each evaluator; the treasury is deterministic, played draw by draw on request. |
| Nested groups | IMPLEMENTED | `crates/phoenix-storage/src/nested.rs` and `routes/groups_nested.rs` carry groups with any number of visibility parents and at most one authority parent (a second is refused, never replaced), and relays that carry `forwarded_from` plus a hop guard that stops a runaway relay. |
| Alpha-to-Alpha peer network | PARTIAL | See Peer network. |
| Free model gateways & fail-closed routing | PARTIAL | The router resolves a model or fails closed; the keyless free catalogue and health probes are not. |
| Provider settings catalog and BYOK | PARTIAL | `GET /api/models/providers` returns the shared frontend's Alpha-compatible provider catalog array (18 bundled metadata entries, with operator TOML override and owner-scoped SurrealDB-saved provider status); `/api/models` includes the frontend's model and reasoning-vocabulary fields while retaining Phoenix's prior `data` property, and lists saved owner-scoped model metadata; `GET /api/models/{model_id}` reads those entries. Thread runs construct a request-local router for a saved model using the authenticated owner's decrypted SurrealDB credential and retain usage, metrics, capture-redaction and breaker state. Dynamic endpoints are revalidated, DNS-pinned, and redirect-disabled; providers must use an enabled operator adapter, a Phoenix provider profile, an explicitly OpenAI-compatible catalog entry, or a custom OpenAI-compatible endpoint. Entries report `runtime_applied: false` because the process-wide router is unchanged. OAuth-only auth, other unsupported protocols, and Alpha's free-gateway router/cooldown behavior remain unported. Provider keys are AES-256-GCM encrypted and responses contain only a masked suffix/reference. Source-only and unverified. |
| System One computer control | PARTIAL | `crates/plugins/tools/phoenix-tools/src/computer.rs` with `/api/computer/policy` and `/api/computer/dispatch` carries the guards: the policy is off by default, an `ElementAction` has no coordinate, selector, key or text field by construction, dispatch re-resolves against a fresh observation (a gone element, a sentinel from another capture or an unallowed window is refused), and clipboard paste is a separate opt-in. The OS probe that produces the observation is not inside Phoenix; an adapter supplies it. |

## 4. Frontier cognitive intelligence & optimization

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Agentic Variation Operators (AVO) | IMPLEMENTED | `crates/plugins/learning/phoenix-evolution/src/avo.rs` carries operators over prompt bodies: each operator is a deterministic rewrite that tightens, splits or falsifies a prompt, applied to a candidate that is then probed and kept or dropped by the same gates as any other candidate. |
| Mixture of Agents (MoA) | IMPLEMENTED | crates/plugins/models/phoenix-models/src/mixture.rs and the opt-in mixture tool ask the same question of every configured model and report each answer as a perspective. A model that could not answer is reported as a failed perspective with its reason, and secrets and private data are redacted before the answers are reported. |
| Epistemic belief evaluation | IMPLEMENTED | POST /api/memory/beliefs/check checks claims against a ground truth the operator provides. A claim the ground truth does not cover is unknown: the check never turns silence into a verdict. |
| Dreaming consolidation | PARTIAL | See section 12. |
| Strategic discipline council | IMPLEMENTED | The council is the multi-perspective review: the same judgement is asked of every configured model and the report keeps the perspectives apart, so a disagreement is visible instead of averaged away. |
| Quality council & evidence matrix | IMPLEMENTED | The council tool asks several models to judge a question against the evidence and reports each perspective separately, with the supporting, opposing and unsure counts and whether the perspectives agreed. A perspective that could not answer is reported with its reason. |
| Consequence simulation | IMPLEMENTED | Before a call is parked for approval, the consequence simulation names the paths it reaches, the protected ones among them and whether the change can be taken back. It is recorded as a 	ool.consequence event; a shell command's effect is reported as unknown rather than guessed. |
| System One decision models | IMPLEMENTED | `POST /api/quality/decision` makes a decision under a typed model - `choice` over a fixed set of options, `score` inside a fixed range, or `noul`, an abstention. An answer that does not fit the model is refused with the reason rather than recorded, and the record carries the model it was made under so it cannot be read back as another model. A confidence gates the decision: below the threshold the deterministic fallback is taken - the one the caller names, or an abstention - and the answer that was refused is still recorded. |
| Staged group deliberation (War Room) | IMPLEMENTED | See War rooms. |
| Cross-agent taint screening | IMPLEMENTED | Every tool output is screened for instruction-override and exfiltration patterns before it re-enters a prompt. A detected payload is redacted, the run records a 	ool.output_screened event, and the screen never quotes the payload it found. |
| Intelligence control plane | PARTIAL | `/api/ops/*` reports health and usage; the evidence ledger, journal integrity and replay reservoir are not. |

## 5. Code agentic core & developer tooling

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Pre-commit AST guardrail | PARTIAL | The syntax_guard module checks a write against the format its path names before it reaches the disk: JSON and TOML are parsed exactly and a broken file is refused. YAML and Python are reported as 
ot_checked rather than as a pass, because Phoenix cannot parse them here. |
| Git shadow checkpoints & 1-click rollback | IMPLEMENTED | `crates/compat/storage/phoenix-checkpoint` records the working tree on `refs/phoenix-checkpoints/<id>` without moving a branch or staging anything; `phoenix checkpoint {create,list,diff,restore}`, `/api/checkpoints` and the opt-in `checkpoint` tool drive it. A restore is held for an explicit approval. |
| Automated test & repair | IMPLEMENTED | POST /api/repair/classify parses what a test run printed and gives it a class from the shared nineteen-class taxonomy, then says whether a fix is known for it. The classification is deterministic: the same output always gives the same class and the same proposal, or the same refusal. |
| Repository map AST generator | IMPLEMENTED | GET /api/repo-map reads the imports of the workspace's Rust, TypeScript, JavaScript, Python and Go files, resolves them to the files they name and reports the graph: what depends on what, which modules everything leans on, and which groups of files depend on each other in a circle. The extraction is lexical rather than a full parse, and an import that names something outside the map is reported as external rather than guessed at. |
| AST-grep search and rewrite | PARTIAL | crates/plugins/tools/phoenix-tools/src/ast_grep.rs and POST /api/ast-grep/search carry structural search and rewrite over a code mask that skips strings and comments, with limits, named patterns and a refusal to rewrite a tree the pattern does not name. It is not a full tree-sitter grammar engine; the pattern grammar covers Alpha's structural subset. |
| Repo twin inspection | IMPLEMENTED | `POST /api/repo-twin/preview` copies the working tree into a shadow, applies the proposed writes and removals to the copy, and reports the difference: the files that would be added, modified or removed, with the content before and after. The working tree is read and never written, and the report says so, and the shadow is deleted whether the preview worked or not. A path that climbs out of the tree is refused. |
| Hashline line-level editing | IMPLEMENTED | `phoenix_apply_patch::hashline` addresses a line by the hash of its content, so an edit lands on exactly that line or on nothing: an anchor that two lines carry is refused as ambiguous, and a set of edits where one anchor cannot be resolved refuses the whole set. `POST /api/hashline/read` returns the lines with their hashes and `POST /api/hashline/edit` replaces them. |
| Sandboxed Python & Bash REPL | PARTIAL | `crates/plugins/tools/phoenix-python` and the sandboxed shell exist; there is no persistent REPL session. |
| Visual artifact & UI verification | PARTIAL | `crates/plugins/tools/phoenix-tools/src/artifact_verify.rs` and `POST /api/artifacts/verify` verify a generated artifact before it is shown: typed widget, SVG, math, table and React component kinds, checked against the limits under deterministic structural checks. The rendering and the browser-side inspection are outside Phoenix. |

## 6. Security enclave & governance

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Astra security enclave & scoped credential vault | PARTIAL | The credential-request surface and the secrets policy exist; a per-tool scoped vault is not. |
| Smart command approval gate | IMPLEMENTED | The execpolicy risk heuristic, the approval flow, session grants and auto-review decide every shell call. |
| Emergency stop (Estop) | IMPLEMENTED | POST /api/estop raises a global pause sentinel and POST /api/estop/{id}/clear releases it. The sentinel is a stored row, not a flag in memory, so it survives the restart it is most likely needed for, and a run checks it before the run is created, so a refused turn leaves no run behind. |
| Trajectory flight recorder | IMPLEMENTED | Run events, tool lifecycle events and redacted payloads are persisted per run. |
| Universal artifact lineage | IMPLEMENTED | `crates/phoenix-storage/src/artifacts.rs` — SHA-256 digests chained per path, with `/api/artifacts` and `phoenix artifacts`. |
| Deterministic token budgeting & cost telemetry | IMPLEMENTED | The budget tracker is checked before every model and tool call; usage and cost are persisted per request and per run. |
| Deterministic security audit | IMPLEMENTED | `GET /api/security/audit` runs the local offline checks and reports findings with severity and evidence. |

## 7. Omnichannel messaging hub & integrations

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Nine channels | EXCLUDED | The nine messaging channels are out of scope for this port: the request was everything in Alpha's feature list except the channels. They are Telegram, Slack, Feishu/Lark, WeChat, WeCom, DingTalk, Discord, Buzz and Signal. |
| Scheduled automations & blueprints | PARTIAL | Scheduled tasks exist; the blueprint library and the incident track do not. |
| OpenAI-compatible chat gateway | IMPLEMENTED | `POST /v1/chat/completions` serves the OpenAI-shaped contract. |
| GitHub webhook automations | IMPLEMENTED | POST /api/webhooks/github verifies the payload with the shared secret, narrows the event to the operator's list and starts a turn. |

## 8. Presentation layer: desktop & web UI

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| One-click Windows desktop app | NOT_STARTED | No desktop shell. |
| Next.js 15 web workspace | PARTIAL | `apps/web` is a served workspace with chat, threads, tasks, the review queue and the workforce panel; it is not the Next.js application. |
| Agent response workspace | PARTIAL | The transcript, tool output and run inspection exist; the diff pane, browser pane and Markdown export do not. |
| Workspace-aware lion companion | NOT_STARTED | The companion is a desktop element that clears navigation and carries the chat; Phoenix has no such surface. |
| Complete on-device chat history | IMPLEMENTED | Messages page from a cursor (`/api/threads/{thread_id}/messages/page`), a thread exports (`/api/threads/{thread_id}/export`), and `POST /api/threads/restore` restores an export as a NEW thread titled `Restored:`; an unknown export version is refused, already-present messages are skipped and counted, and a dry run counts without writing. `crates/phoenix-storage/src/restore.rs` owns the behavior. |
| Bot-led multi-bot projects | IMPLEMENTED | `crates/phoenix-storage/src/bot_led.rs` with `/api/projects/{project_id}/members`, `/api/projects/{project_id}/members/{bot_id}` and `/api/projects/{project_id}/lead`: the crew carries roles, the lead is one by a partial unique index (`idx_project_members_lead`), a second lead is refused until the first steps down, and removing the lead frees the seat. |
| Bot-scoped chats | IMPLEMENTED | `threads.bot_id` and `chat_scope` carry the selected specialist into the conversation: the scope is set (`PUT /api/threads/{thread_id}/bot`) before the first turn, an active chat restores its specialist from exactly this metadata, and a specialist the workforce does not know is refused. |
| Projects tab | PARTIAL | The project surface exists in the API; the browser view does not. |
| Persistent project instructions | IMPLEMENTED | A project carries instructions that every turn of every attached thread reads. The read is owner-scoped: the project's own instructions are read for every thread and an instruction that names an owner is read only for that owner's threads. The instructions are carried on the request as user-level guidance, so the conversation keeps the user's own words, and they grant no tool and no permission. An instruction that matches a hostile pattern is refused rather than carried. `GET/POST /api/projects/{id}/instructions` and `GET/POST /api/projects/{id}/instruction-threads`. |
| Bot detail page | PARTIAL | The API reports the bot; the page does not exist. |
| Free local real-time voice | EXCLUDED | Voice is out of scope for the Phoenix runtime: it needs an audio capture and playback path that the local-first design does not carry. Recorded in `CODEX_PARITY_PROGRAM.md` §14.1 as an exclusion for the same reason. |
| Phoenix realtime voice WebSocket | PARTIAL | Phoenix now has a secured PCM WebSocket at `/api/multimodal/voice`, configured STT, push-to-talk transcription and energy-based hands-free endpointing. Wake-word recognition, WebRTC/neural VAD, local STT fallback and in-flight provider cancellation remain unimplemented. See [`REALTIME_VOICE.md`](REALTIME_VOICE.md); this source change is not yet compiled or runtime-verified. |
| Milo the lion companion | NOT_STARTED | The inline companion is a desktop element that roams and can be petted; Phoenix has no such surface. |
| Self-healing Windows startup | PARTIAL | The supervisor chains the watchdog half: it supervises the engine process with a journal, health checks, a restart policy with backoff and recovery actions (`crates/hosts/phoenix-supervisor/`), and the engine exposes `/api/live`, `/api/ready` and `/api/vitals`; the tray and the shipped service installer remain. |
| Guarded GitHub source auto-update | NOT_STARTED | Phoenix does not update itself from a published release; the git shadow checkpoints record the tree, they do not advance it. |
| Interactive canvas & generative UI | PARTIAL | Typed artifacts can be verified before they are shown (`crates/plugins/tools/phoenix-tools/src/artifact_verify.rs`); the live canvas itself is the frontend's surface. |

## 9. Self-knowledge, durability & autonomous operations

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Self-tuning | IMPLEMENTED | `crates/plugins/learning/phoenix-evolution/src/self_tuning.rs` tunes the runtime itself: a canary runs a candidate against the baseline under a budget, the marginal signal is measured from the run, and the tuner keeps or drops the candidate on that evidence. |
| Self-repair verification | IMPLEMENTED | The repair loop verifies its own work: an attempt that passes ends the loop, an attempt that fails is classified and recorded, and a loop that cannot pass hands the work over with what it tried. A loop cannot report success it did not observe. |
| Arena tournaments | IMPLEMENTED | POST /api/arena/tournament runs a single-elimination bracket over strategy cards. The comparison is blind, a tie is broken by a fixed rule so the result never depends on the order the answers arrived in, an unjudged answer cannot win, and a tournament that runs out of rounds says it did not finish. |
| War Room | IMPLEMENTED | See War rooms: the deliberation, its rounds and its quorum policy are durable, and the agreement is measured from the recorded contributions. |
| External Alpha | PARTIAL | See Peer network. |
| Dashboard | PARTIAL | The console surface (`/api/console/*`) reports stats, runs, usage and insights. |
| Vitals & reliability view | IMPLEMENTED | `/api/system/vitals` and `/api/ops/reliability`. |
| Self-knowledge (self-inventory plane) | PARTIAL | `GET /api/intelligence/inventory` and the `capability` tool report the tools, the skills, the MCP servers, the models, the bots, the capabilities, the mounted plugins, the memory and the goals. A registry that could not be read reports `count: null`, never `0`. The eleven-registry protocol and the `list`/`describe`/`health` split for every registry are not complete. |
| Code index | IMPLEMENTED | The `code_index` tool answers a bounded symbol lookup: name, kind, signature, `path:line` and the one-line documentation above it. A function body is never returned. Rust, TypeScript, JavaScript, Python and Go are covered. |
| Cognitive memory | PARTIAL | `crates/plugins/memory/phoenix-memory/` implements the full taxonomy in one record store: the five CoALA cognitive tiers, the time horizons, Alpha's content classes and the meta classes, each with its own retention, context weight and rules. The five structured tiers write their projection in the same transaction as the record. The owner-scoped filesystem store and its snapshots do not. |
| L1 capture observability | PARTIAL | See section 12. |
| Memory extraction health | PARTIAL | `GET /api/memory/health` and `phoenix memory health` report what the store captured and from where, how much of it has faded, whether the full-text index still matches the records, and whether the contradictions have been settled. The report names the problems it finds. A per-source extraction *rate* against an expected volume is not measured. |
| Coding-task repository memory | PARTIAL | The scope axis isolates a repository or a task from the workspace, and the record store keeps them apart; the automatic capture of a coding task's repository state is not. |
| L1 secret protection | PARTIAL | `MemoryService::write` now uses the shared Phoenix `Redactor` before hashing, deduplication, indexing, embedding, and persistence; staged proposals are scrubbed before their pending payload is stored; credential-shaped scope/workspace/agent/key identifiers are rejected. The API's direct episodic/semantic/procedural/working writes redact text and structured traces too. This does not retroactively scan existing records; privacy-controlled preferences keep their separate sensitivity/consent semantics, and direct non-API repository writes are not wrapped. Source-only; tests authored but not run. |
| Prospective reminders | PARTIAL | Prospective memory rows exist with their trigger and due time, and the `prospective` type is in the taxonomy; the "remind me to …" capture and its natural-language due time are not. |
| ReasoningBank | PARTIAL | The skill library records use and pins, and a procedure memory now carries measured wins and attempts: `record_procedure_outcome` moves its confidence on the evidence, and the `memory_outcome` tool reports it. |
| APEX executive control plane | IMPLEMENTED | `crates/plugins/delegation/phoenix-orchestrator/src/apex.rs` with `/api/apex/*`: one autonomy contract gates the cycle, a decision may be recorded while the plane is `awaiting_approval` (a decision is not its own execution), the emergency stop engages and releases and clears the locks, and the status projection is readable. Cycles run through `POST /api/apex/cycle`. |
| Durable runtime | PARTIAL | Run recovery at startup and the queue are durable; connectivity as state and the per-effect `UNKNOWN` ledger are not. |
| Workflow fork, dry run & templates | PARTIAL | See section 3. |
| Failure classification | IMPLEMENTED | See section 3. |
| Company OS | IMPLEMENTED | See Companies. |
| Autonomous AI Software Enterprise | IMPLEMENTED | See section 3. |
| Swarm modes | PARTIAL | Four strategies exist; Alpha's ten topologies are not. |
| Swarm worker types | PARTIAL | The scheduler, the subagent worker and the bot worker exist; the isolated coding worktree worker does not. |
| Subagent types | PARTIAL | Seven focus roles exist; the named deep-* subagent presets do not. |
| Memory subsystems | PARTIAL | The cognitive, working, procedural, prospective, affective, reflective and parametric tiers exist, and the shared/agent/workspace/project scopes isolate them; the dreaming, scenario, utility, fabric, fusion and wiki tiers do not. The dreaming pass exists and only links — it never removes or rewrites a record. The shared scope also has a consensus report: it groups the records by subject, says which statements several agents made and which they did not, and writes the divergences into the same conflict table the single-agent detector uses. |
| Alpha-to-Alpha peer network | PARTIAL | See Peer network. |
| Free model gateways & fail-closed routing | PARTIAL | Configured keyless provider probing now performs live provider catalog requests and persists owner-scoped results; local endpoint health probes are bounded to loopback. Alpha's separate free-gateway catalog, eligibility/cooldown router and daily model sync lifecycle remain unported. See section 3. |
| System One computer control | PARTIAL | See section 3. |

## 10. Harness² (recursive harness improvement)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Immutable harness bundles | IMPLEMENTED | crates/plugins/learning/phoenix-evolution/src/bundles.rs stores bundles content-addressed, with a lineage carried by base_bundle_id; applying never overwrites an existing bundle, and a bundle's parts are checked against their digests. |
| Two bounded proposals | IMPLEMENTED | `crates/plugins/delegation/phoenix-orchestrator/src/proposals.rs` carries two scopes, general and task, each proposal bound to a hypothesis and a falsification condition: a proposal that cannot say how it would be proven wrong is not accepted as a proposal. |
| Isolated probing | PARTIAL | `phoenix worktree` gives a candidate an isolated workspace. |
| Eight-question contrast | IMPLEMENTED | `crates/plugins/delegation/phoenix-orchestrator/src/contrast.rs` judges by eight deterministic validators, the `confounded` verdict outranks every other, and a comparison resting on a single run is flagged. The same answers give the same verdict. |
| Composition with baseline retention | PARTIAL | Promotion keeps the previous version so it can be restored. |
| Evidence-gated experience library | PARTIAL | The memory subsystem has an experience library: a situation, an action, an outcome and the runs that are the evidence. An experience is gated — one successful run is an anecdote, not a rule, and it may only be applied once it has enough supporting evidence. |
| Promotion ladder | PARTIAL | Candidate → approval → promote → rollback exists; the static-validation, probe, regression, shadow and canary rungs do not. |
| Atomic activation & one-step rollback | IMPLEMENTED | `phoenix evolution promote`/`rollback` with the previous version retained. |
| Budget enforcement | IMPLEMENTED | The evolution run is bounded by iterations, time, token and cost. |
| Production posture | PARTIAL | The subsystem is off until a target is named. |
| Kill switch | PARTIAL | The workforce fleet kill switch exists; no harness-specific switch does. |
| Harness Lab UI | NOT_STARTED | The harness reports exist as the API and the CLI; the live stage timeline, the candidate diffs and the budget meter do not. |
| Experience library maintenance | PARTIAL | `POST /api/harness/experiences/maintain` is administrator-only and report-only by default; explicit `apply: true` marks expired records stale and duplicate lessons superseded in the SurrealDB capability ledger, with optimistic-version checks and atomic per-record journal events. No experience is deleted. Opposing findings remain human-reviewed. Supersede updates the keeper's reverse pointer as a second version-guarded record/event write; a failure is reported as partial, with the superseded entry's forward pointer preserved for recovery. Applying refuses a scan at the 500-record limit because no ledger cursor exists. Automatic sentinel scheduling is not verified for this route. Source-only; authored tests have not been run. |
| Adaptive recursion | IMPLEMENTED | `crates/plugins/learning/phoenix-evolution/src/recursion.rs` recurses on a marginal-improvement signal with a complexity estimate and an adaptive stop, and the base bundle to recurse from can be overridden per run. |
| Bounded parallel exploration | IMPLEMENTED | `crates/plugins/learning/phoenix-evolution/src/parallel.rs` runs candidates in parallel, each in its own isolated workspace, under a bound the run names rather than a scavenged default. |
| Cross-domain/cross-model transfer tests | IMPLEMENTED | `crates/plugins/learning/phoenix-evolution/src/transfer.rs` runs transfer tests over held-out tasks: a candidate that only fits its training domain fails the gate, and the report carries the held-out result beside the in-domain result. |

## 11. Slash command system

Alpha exposes 454 slash commands over 15 categories. Phoenix's terminal interface answers a
much smaller set, and the difference is a scope decision rather than an oversight: the
commands are thin wrappers over subsystems, and Phoenix exposes the subsystems directly
through the CLI, the API and the `phoenix <noun>` commands. The `phoenix` subcommand list is
the operative surface; the TUI's `/` commands are a convenience over it.

Phoenix also exposes `/api/commands` catalog, search, execution, auto-trigger,
lifecycle-rule, and phase-transition routes. Its auto-trigger definitions and public
lifecycle-rule catalog share one Rust rule registry, so listed defaults stay aligned
with detection and phase dispatch. These routes do not mean Alpha's 454 command handlers
have been ported: catalog/search responses now say whether each entry has a handler,
catalog listing reports total and executable counts, and unsupported system or gated
commands are not advertised as executable. Review-gated calls return an Alpha-shaped
`approval_required` result with `executed: false`; Phoenix clearly reports that it has
no trusted approve-and-resume path yet. Disabled command catalogs reject execution;
unsupported system commands are rejected, and auto-trigger responses normalize those
rejections to a machine-readable no-handler verdict.

Alpha's concrete backend handlers (`backend_handlers.py` and
`module_a_handlers.py`) now have native Phoenix counterparts in
`routes/command_handlers.rs`: the skill create/list/test family through
`phoenix_skills`, the retired `/loop` mutators refusing by name with the real
loop surfaces named, `/loop:status`/`/goal:status` over the durable goal-loop
repository, `/goal create` recording a real dispatched goal loop,
`/goal:decompose` and `/boost` through the plan-mode planner,
`/subagent:spawn`/`/subagent:list` through the capability ledger plus the
managed-subagent surface, `/doctor`, `/security-review` and `/security audit`
as real fail-closed probes, `/mode` on the plan-mode mode store, `/learn`,
`/moa`, `/usage`, `/schedule`, `/grill-me`, `/teamwork-preview`,
`/self-heal` and a `/compact` that performs the thread route's durable
compaction when a thread scope is supplied. These are source-written and
unverified; Alpha's SkillScan-specific probes, its retired-loop record store,
and the autonomous-engine intent layer behind natural-language triggers remain
unported.

| Alpha category | Phoenix status | Evidence and remaining work |
|---|---|---|
| Core / help | PARTIAL | `phoenix doctor`, `phoenix features`, `phoenix --help`. `/commands` does not exist. |
| Mission / goal | PARTIAL | `phoenix` goals are API-only; there is no goal command family. |
| Agent management | PARTIAL | `GET/POST /api/agents`, `GET/PUT/DELETE /api/agents/{name}`, and `GET /api/agents/check` are registered. New profiles use owner-scoped workforce bot profiles and the AgentRunner; built-in role output is preserved with an additive custom-agent list. Tool/skill/subagent allowlists and supported per-profile sampling/reasoning settings are wired. Provider-specific thinking mode now uses explicit per-model support and configured request parameters. Legacy ledger profiles remain compatibility-only, and this source has not been compiled or tested. |
| Swarm | PARTIAL | The terminal's /swarm lists the swarms; the rest of the swarm surface is API-only. |
| Research | PARTIAL | The `deep_research` tool exists; there is no `/research` family. |
| Memory | IMPLEMENTED | `phoenix memory {types,list,recall,overview,preferences,graph,conflicts,resolve,consolidate,decay,reinforce,outcome,summarize,benchmark,backup,restore,export,import,pending,approve,reject}` plus the `memory_read`/`memory_write`/`memory_forget`/`memory_outcome`/`memory_preference` tools and the `/api/memory/*` routes. |
| Security | PARTIAL | `phoenix-sandbox` wraps Linux commands with bubblewrap, macOS commands with Seatbelt, and Windows commands with the restricted-token helper. Windows cannot enforce deny-read or deny-network rules; Phoenix now refuses either policy instead of silently running the command with weaker isolation. The Windows sandbox shell tool is also hidden when a deny-network policy is configured. Trusted-local execution is still an explicit reduced-trust mode, not OS isolation. |
| Planning | PARTIAL | The `update_plan` tool. |
| Verification | PARTIAL | The review queue and `phoenix exec --review`. |
| Context | PARTIAL | Compaction and the context fragments. |
| Runtime | PARTIAL | `phoenix doctor`, `/api/ops/*`. |
| Code / Git | PARTIAL | `phoenix worktree`, `phoenix apply`. |
| Model | IMPLEMENTED | `phoenix models`. |
| Workflow | PARTIAL | The workflow API. |
| Autonomy / APEX | PARTIAL | `phoenix evolution`; no `/apex` family. |
| Browser | PARTIAL | The opt-in CDP toolset and authenticated `POST /api/threads/{thread_id}/browser/navigate` use an owner/thread-scoped browser session. `WS /api/threads/{thread_id}/browser/stream` now streams bounded JPEG frames and allowlisted controls through that same session; see [`BROWSER_STREAM.md`](BROWSER_STREAM.md). Existing browser tools remain opt-in. The frontend has no live-frame socket consumer yet, and this source change has not been compiled or runtime-verified. |
| Computer | PARTIAL | See section 3. |
| Knowledge | PARTIAL | The memory and skill surfaces, and the terminal's /skills and /tools. |
| Experience | NOT_STARTED | The experience library is stored and gated by evidence; there is no /experience surface over it. |
| Consensus / Negotiation | PARTIAL | The shared memory scope has a consensus report: it groups the records by subject, says which statements several agents made and which they did not, and records the divergences as conflicts the operator resolves. The agents do not negotiate with each other, and the comparison is lexical rather than model-based. |
| Teamwork | PARTIAL | The board, the inbox and the swarm message plane. |
| Session | PARTIAL | `phoenix threads`, `phoenix queue`, `phoenix trace`, `phoenix exec --resume/--fork`. |
| Skills | IMPLEMENTED | `phoenix skills` and the `skill`/`skill_manage` tools. |
| MCP | IMPLEMENTED | `phoenix mcp {list,refresh,resources,call}`. |
| Self-healing | PARTIAL | The memory subsystem heals itself: the sentinel rebuilds a drifted full-text index, re-embeds the records whose vector came from a model that is no longer configured, expires the records that outlived their window, clears the working-memory slots that were never cleared, and retires the experiences that stopped working. It repairs the memory, not the agent: a run that fails is classified, not retried into a loop. |
| World | PARTIAL | Phoenix has `GET /api/world` (`crates/hosts/phoenix-api/src/routes/world.rs`) over the owner-scoped memory repository, returning held/contested beliefs and retracted counts. The Alpha-style `/world`, `/world inspect`, `/world refresh` and `/world changes` command family is not wired to native handlers, and the frontend currently has no `/api/world` consumer. |

## 12. Memory systems (advanced)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| DeerMem (L1) | PARTIAL | Phoenix's primary runtime memory repository is owner-scoped SurrealDB, with a SQLite compatibility/reference implementation retained for existing local workflows. The typed memory service combines full-text and vector retrieval with reciprocal rank fusion; Alpha's file-based store and its staleness propagation do not. |
| Cognitive memory | PARTIAL | The tiers exist, are written as one transactional record plus projection, and are consolidated into each other; the owner-scoped filesystem store and its snapshots do not. |
| Episodic memory | PARTIAL | Episodic records exist with their trace, their strength and their salience, and the consolidation pipeline distils strong ones into facts with `derived_from` edges; parent linking does not. |
| Semantic graph | PARTIAL | Semantic records exist with a subject, predicate and confidence. `POST /api/memory/cognitive/reconcile` detects same-subject/same-predicate conflicting objects, atomically applies Alpha's recency/confidence state policy, persists the winner in `superseded_by`, and stores idempotent conflict-decision evidence in the separate `semantic_memory_conflict` table in SurrealDB (and its SQLite compatibility table). `GET /api/memory/cognitive/conflicts` exposes owner/scope-filtered history and the Memory view displays it. Migration `0073_semantic_conflict_evidence.sql` is additive and has a reverse script for SQLite; the SurrealDB schema remains additive on downgrade so older Phoenix versions can safely ignore the extra table. Export the evidence before applying the destructive SQLite down migration. Typed and weighted graph links and Ebbinghaus decay exist for primary memory records. Source-only; tests are authored but not run. |
| Procedural skill memory | PARTIAL | The skill library records proposals, revisions, pins and usage, and a procedure memory now carries measured wins and attempts that move its confidence; strength-based ranking is not. |
| Working memory | IMPLEMENTED | The working tier is stored, bounded and keyed, and a keyed slot is overwritten in place. Reconciliation removes expired entries individually and preserves active task state; repository failures are surfaced through the API. |
| Affective memory | PARTIAL | Every record carries a valence and an arousal, the model judges the tone of what it writes, and a strongly felt record fades more slowly than a flat one; there is no sentiment extraction over the conversation. |
| Codebase memory | IMPLEMENTED | See Code index. |
| L1 capture observability | PARTIAL | The health report says what was captured, from which source and of which type, and the turn episode is recorded with the run that produced it; a per-source capture *rate* against an expected volume is not measured. |
| Memory extraction health | PARTIAL | See section 9. |
| L1 secret protection | PARTIAL | See section 9. |
| Prospective reminders | PARTIAL | See section 9. |
| ReasoningBank | PARTIAL | See section 9. |
| Dreaming consolidation | PARTIAL | The consolidation pipeline runs on an interval in the server and promotes strong episodes into facts and reinforced short-term records into long-term ones; the "dreaming" pass that reorganises the memory unattended exists too, and it only links — it never removes or rewrites a record. It is not Alpha's offline dream cycle. |
| Memory consolidation (lossy) | PARTIAL | Deduplication, expiry and the per-type item cap are lossy consolidations and they run; the pass that deliberately discards is not. |
| Honest memory consolidation | PARTIAL | Consolidation is proposed before it is applied: `phoenix memory plan` computes what the pass *would* do and changes nothing, and the operator applies or refuses it with `phoenix memory decide`. Every action is re-checked against the live store when it is applied, so a stale plan is applied partially rather than wrongly. A consolidation is not yet proposed for approval *by the system* before it is even planned. |

## 13. APEX, autonomy & self-improvement

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| APEX executive control plane | IMPLEMENTED | See section 9. |
| APEX agent roles | IMPLEMENTED | `crates/plugins/delegation/phoenix-orchestrator/src/apex.rs` defines the executive, planner, worker, reviewer and observer roles, each with its own specialization, delegation limit, isolated-workspace requirement and reviewer flag; `POST /api/apex/agents/spawn` spawns through the factory, and a role that requires an isolated workspace and is not given one is refused. |
| APEX agent factory | IMPLEMENTED | The factory spawns with a name it may refuse and replace, tracks the refusals per spawn, and releases the name when the agent is released (`crates/plugins/delegation/phoenix-orchestrator/src/apex.rs`); a spawn consults the emergency stop, and a stopped plane makes nothing. |
| APEX auto-acceptance | PARTIAL | The operator review queue is the acceptance gate. |
| APEX locking | IMPLEMENTED | `LockRegistry` holds named locks with holder-only release, a TTL with automatic free and single-owner semantics (`crates/plugins/delegation/phoenix-orchestrator/src/apex.rs`); `POST /api/apex/locks` takes one, `DELETE /api/apex/locks/{name}` releases. |
| APEX strategy | IMPLEMENTED | `resolve_strategy` (`crates/plugins/delegation/phoenix-orchestrator/src/apex.rs`) resolves a goal to an execution plan, choosing among solo, parallel and reviewed strategies as ordered steps; `POST /api/apex/strategy` serves the resolution. |
| Autonomous upkeep | PARTIAL | The skill curator is an upkeep pass. |
| APEX invariants | IMPLEMENTED | GET /api/invariants runs the named runtime self-checks and fails loudly: a broken invariant answers with a service-unavailable rather than a report nobody reads. The checks are the failure taxonomy being complete, the migrations having distinct names, and the tools having distinct names. A check that panics is a failure, not an absence of one. The registry is in `phoenix-core/src/invariants.rs` and is exercised there; the route that runs the checks is the thin part. |
| RSI (recursive self-improvement) | IMPLEMENTED | See Predictive RSI: the forecast is advisory, it never changes what a run does, and a forecast that was never checked is reported as unproven. |
| Self-improvement verification | PARTIAL | The evolution gate compares against a baseline dataset. |
| Self-tuning | IMPLEMENTED | See section 9. |
| Self-repair verification | IMPLEMENTED | See section 9. |
| Sentinel repair loop | IMPLEMENTED | See section 3. |
| Kibitzer metacognitive supervision | IMPLEMENTED | See section 3. |

## 14. Additional subsystems

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Arena tournaments | IMPLEMENTED | See section 9. |
| AVO | IMPLEMENTED | See section 4. |
| Capability mesh | IMPLEMENTED | `crates/phoenix-storage/src/capability.rs`, `routes/capability_mesh.rs`. |
| Company OS | IMPLEMENTED | See Companies. |
| Autonomous AI Software Enterprise | IMPLEMENTED | See section 3. |
| Mod kernel | IMPLEMENTED | The chain is ordered and the order is the policy: the first rule that holds or denies a command decides, and the rules after it are still read and recorded so a reader of the ledger can see what the chain would have said. A hold goes into a durable queue rather than being refused, `POST /api/mods/holds/{id}/resolve` acts on one, and every decision is written to the ledger with the actor that made it. |
| Multimodal | PARTIAL | See section 3. |
| Execution modes | IMPLEMENTED | See section 3. |
| War rooms | IMPLEMENTED | See section 3. |
| Teams | PARTIAL | See section 3. |
| Companies | IMPLEMENTED | See Companies. |
| Skills workshop | PARTIAL | See section 3. |
| Subagent batches | PARTIAL | The owner-scoped SurrealDB API creates durable child runs, reports progress, supports pause/resume/cancel/retry/export, idempotency, stable item keys, bounded admission, compact paginated responses, result retention, and acceptance metadata. Source registers a first-party context-authorized `batch_task` plugin sharing the HTTP persistence path and recovery wakeup. A source-only evaluator measures Alpha's supported exact-text and non-empty artifact readback criteria from owner-scoped Phoenix run messages plus correlated successful tool events. `auto_test_and_repair` now detects fixed Python, Node, Cargo, or Go argv commands only when the executable is already operator-allowlisted; it runs through the workspace jail, write-intent journal, and configured sandbox and emits a bounded exit-code receipt. The exact `Auto-detected project test suite passes.` criterion requires the unique latest correlated receipt, exit code 0, zero failures, and complete output. Caller commands, unsupported projects, timeouts, truncation, and ambiguous evidence remain unverified. Source-only; compilation/runtime verification is pending. Richer hierarchical execution and recovery of the claim-to-run-creation crash window remain outstanding. |
| Input polish | IMPLEMENTED | `POST /api/input-polish`. |
| Suggestions | IMPLEMENTED | `/api/suggestions/*`. |
| Ops integration | IMPLEMENTED | `/api/ops/*`. |
| Deliveries | IMPLEMENTED | POST /api/runs/{id}/deliveries records what a run handed over. The write is idempotent: the same run and kind are recorded once, and the answer says whether this call was the one that wrote it. |
| GitHub webhooks | IMPLEMENTED | The payload is verified with the configured shared secret before it is read, the event is narrowed to the operator's list, and the turn runs in the configured workspace. |
| MCP tasks | PARTIAL | See section 3. |
| Agent messages | IMPLEMENTED | The message plane and the inbox. |
| Assistants compat | PARTIAL | The inbound /v1/assistants and /v1/threads surfaces are served over bots, threads, messages and runs (crates/phoenix-storage/src/assistants.rs); run execution stays with the pipeline's own queue. |
| Goal contracts | IMPLEMENTED | See section 3. |
| Goal integrity | IMPLEMENTED | See section 3. |
| Group coordination | PARTIAL | The five Alpha routes are implemented in source on the SurrealDB capability ledger. See section 3 and `ALPHA_BACKEND_PARITY.md`. |
| Jobs | IMPLEMENTED | See section 3. |
| Features | IMPLEMENTED | `phoenix features`. |
| Predictive RSI | IMPLEMENTED | See section 3. |
| Capabilities | IMPLEMENTED | The capability mesh. |
| Dashboard | PARTIAL | See section 9. |
| Vitals & reliability | IMPLEMENTED | `/api/system/vitals`, `/api/ops/reliability`. |
| File uploads | PARTIAL | See section 3. |
| Thread management | IMPLEMENTED | The thread surface. |
| Plan mode | IMPLEMENTED | The `update_plan` tool. |
| Scheduled tasks | PARTIAL | See section 3. |
| Side effects | IMPLEMENTED | The journal records a call before it runs, accounts for it when it returns, and marks it unknown when the process died in between. phoenix effects {list,reconcile} and /api/side-effects record and read the verdicts. |
| System monitor | IMPLEMENTED | The system vitals surface. |
| Peer network | PARTIAL, source-only | The Rust API includes frontend-facing pairing, Alpha connection-string invites with a durable SurrealDB replay watermark, transport, conversation and transcript routes, SurrealDB peer persistence, authenticated HTTP/WebSocket delivery, GitHub card rendezvous, opt-in UDP discovery/responder, optional opt-in DNS-SD publishing/browsing, durable pairing throttling, and a drafted opt-in per-peer auto-reply path (`crates/hosts/phoenix-api/src/routes/parity/peer_network.rs`). New outbound bearer writes are encrypted at rest, while legacy rows remain in a conditional upgrade period; this change is not compiled or exercised. mDNS and invite interoperability/race recovery, verified atomic concurrent dispatch claims, signing, and complete legacy-bearer conversion remain incomplete. |
| Self-healing Windows startup | PARTIAL | See section 9. The supervisor owns the watchdog and the OS restart (`crates/hosts/phoenix-supervisor/`); the tray remains. |
| Guarded GitHub source auto-update | NOT_STARTED | Phoenix does not update itself from a published release; the git shadow checkpoints record the tree, they do not advance it. |

## 15. Engine subsystems (deep dive)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Experts | IMPLEMENTED | The panel is a real expert list: an expert carries a domain, strengths and a routing priority; the score counts the task's words the domain or strengths name; the report opens with the expert's own tag and the routing is deterministic (priority, then score, then identifier). `GET/POST /api/experts`, `POST /api/experts/route` and `DELETE /api/experts/{id}` are the operator surface (`crates/plugins/agents/phoenix-agent/src/experts.rs`). |
| Guardrails | PARTIAL | The tool policy, the execpolicy and the hooks are the guardrail layer; there is no risk-class provider plug-in point. |
| Learning | PARTIAL | The staged background review and the skill proposal queue exist; a deferred review queue does not. |
| Metacognition | IMPLEMENTED | See Kibitzer metacognitive supervision: the supervision is what reads a run's own event stream and names the loops, the thrashing and the drift. |
| Metacompiler | IMPLEMENTED | Add-function, rename and doc-comment tasks compile into line-indexed plans and apply against a source; a rename touches only whole words (`crates/plugins/learning/phoenix-evolution/src/metacompiler.rs`). `POST /api/evolution/metacompiler` runs a task through compile and apply. |
| Orchestrator | PARTIAL | `crates/plugins/delegation/phoenix-orchestrator` with the flow expressions and the swarm runtime. |
| Perpetual daemon | PARTIAL | The server drains work on shutdown; there is no heartbeat discovery or consolidation loop. |
| Protocols | PARTIAL | A2A and MCP exist; the MCP task protocol does not. |
| Reflection | PARTIAL | The post-turn learning review is a reflection pass. |
| 140 native tools | PARTIAL | Phoenix ships the tool set listed in `phoenix features`; the catalogue is smaller and every tool is policy-gated. |
| MCP extensions | IMPLEMENTED | The MCP client exposes `mcp.<server>.<tool>` tools and the Phoenix-hosted server speaks the protocol. |
| 24 public skills | PARTIAL | The skill loader discovers any `SKILL.md`; the bundled catalogue is not shipped. |
| Custom skills | IMPLEMENTED | A skill is a directory with a `SKILL.md`; a project can add its own. |
| Plugin system | PARTIAL | The linked plugin kernel with manifests, grants and teardown exists; third-party middleware and router plugins do not. |
| CLI extension management | IMPLEMENTED | `phoenix plugins` covers the whole package lifecycle: `install`, `enable`, `disable`, `remove` and `upgrade`. An upgrade replaces the package and keeps the enabled state, but it does not widen the grants: a package whose new manifest asks for a permission the operator has not granted is left disabled and the permission is named. The version has to increase, and the old package is moved aside first, so a copy that fails leaves a working package rather than none. |
| Docker Compose | PARTIAL | `docker-compose.yml` builds the engine image (`Dockerfile`) and runs one engine service with a restart policy, volumes and a grace period; the hardening (replicas, service health gating in the compose itself) remains. |
| Windows desktop app | NOT_STARTED | There is no desktop shell. |
| Bare metal dev mode | NOT_STARTED | There is no bare-metal development mode. |
| Kubernetes deployment | NOT_STARTED | There is no Kubernetes deployment. |
| Single ingress | NOT_STARTED | The local server binds loopback only. |
| Health checks | IMPLEMENTED | `/api/health` and `/api/ops/readiness`. |
| CI/CD | PARTIAL | `cargo test --workspace` is the gate. |

---

## Counting the port

| Status | Count |
|---|---|
| IMPLEMENTED | 145 |
| PARTIAL | 136 |
| NOT_STARTED | 12 |
| EXCLUDED | 2 |

The `PARTIAL` rows are the plan: each one names the behaviour that is missing, so a slice can
be scoped from the table alone. The `NOT_STARTED` rows that carry the most weight are the
ones Alpha uses as its differentiators rather than its plumbing: the guarded self-update
from a published release, the live /experience and /world surfaces, the harness stage-timeline
UI, the two shell surfaces (the one-click Windows desktop app and the tray), and the remaining
deployment surfaces (Kubernetes, the single ingress, bare-metal mode).
