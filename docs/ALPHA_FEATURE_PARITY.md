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
| 5-pass search pipeline | IMPLEMENTED | `crates/phoenix-research/src/lib.rs` runs discovery, specific evidence, adversarial contradiction, fact verification and synthesis as bounded stages. |
| Targeted knowledge-gap filling | IMPLEMENTED | `phoenix-research` names the gap kinds (`missing_metric`, `missing_benchmark`, `missing_trade_off`, `unresolved_contradiction`, `unsupported_claim`) and runs at most one bounded follow-up stage. |
| Adversarial source juxtaposition | PARTIAL | The pipeline runs a dedicated contradiction stage and keeps contradicting sources; it does not yet pair them into explicit supporting/falsifying pairs. |
| Explicit citation contract | IMPLEMENTED | `Citation` anchors are deterministic (`S1`, `S2`, …) and every source carries `verified`/`unsupported`/`unverified`/`not_checked`; an anchor that no source carries is dropped and the claim is reported as unsupported. |
| `deep_research` tool | IMPLEMENTED | `crates/phoenix-tools/src/deep_research.rs`; opt-in through `[tools] deep_research`, writes the report under `.phoenix/outputs/<thread>/`. |
| AgentEye live-source plane | NOT_STARTED | Phoenix has one search backend; the curated multi-provider catalogue with allowlists is not ported. |
| `deep-research` subagent preset | NOT_STARTED | The research pipeline is a tool, not a subagent preset with its own turn budget. |

## 2. Swarm orchestration & multi-agent workforce

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Bot roster & SOUL protocol | IMPLEMENTED | `crates/phoenix-storage/src/workforce.rs`, `/api/bots`, `crates/phoenix-orchestrator` — bot profiles, isolated prompts, per-bot inboxes. |
| Transactional bot forge | PARTIAL | Bot creation and lifecycle are transactional; the forge's smoke-test-before-alive step and rollback-on-failure are not. |
| Work journal & blocker roll-up | PARTIAL | Bots keep an event journal; the "anything waiting on me?" roll-up across the roster is not ported. |
| Secret-scanned bot templates | NOT_STARTED | No `.alphabot.json` export/import scanner. |
| Bot Forge Doctor | NOT_STARTED | No roster-wide doctor; `phoenix doctor` checks the runtime, not the bots. |
| Bot mode DMs | IMPLEMENTED | `POST /api/bots/{name}/dm` with server-side attribution. |
| Per-bot model configuration | IMPLEMENTED | `bots.model_config`; the assigned bot selects the execution-time model. |
| Multi-agent group chat & swarms | PARTIAL | Swarms, groups and the board exist; a single chat room where bots challenge assumptions and produce one deliverable is not ported. |
| Swarm v2 DAG runtime | PARTIAL | Persisted task DAG, leases, checkpoints and restart recovery exist; the full v2 contract (ordered JSONL audit events, idempotent creation, retry backoff) is not. |
| Automatic topology selection | PARTIAL | `goal_dag`, `sequential_workflow`, `concurrent_workflow` and `agent_rearrange` exist; `mode="auto"` measurement is not. |
| Deliberation & failure telemetry | PARTIAL | Telemetry is recorded per attempt; the early-stopping deliberation test is not. |
| Bounded execution | IMPLEMENTED | Token, cost, step, tool-call and wall-clock budgets, plus pause/resume/cancel. |
| Pre-run swarm projection | NOT_STARTED | The predicted critical path is not reported before a swarm starts. |
| Specification lint before registration | NOT_STARTED | Empty directives and artifacts without acceptance criteria are not refused at registration. |
| Model-use transparency | PARTIAL | Requested override and recorded model label are both stored; the separation is not surfaced in Team Ops. |
| Measured swarm execution signals | PARTIAL | Peak overlap and result share are derivable from the persisted report; they are not surfaced. |
| Typed communication & consensus | PARTIAL | The blackboard, evidence-backed votes and acceptance verification exist in the group/board surfaces; leader election is not. |
| Swarm acceptance in Team Ops | PARTIAL | Acceptance verdicts are persisted; completed-without-criteria is not labelled unverified. |
| Opt-in rubric acceptance judge | NOT_STARTED | Only the evidence mode exists. |
| Opt-in model decomposition | PARTIAL | `POST /api/goals/{id}/plan/generate` asks the model for a plan; the decomposition mode switch is not. |
| Specialist report citation audit | NOT_STARTED | Cited receipts are not cross-checked against recorded tool calls. |
| Deterministic claim grounding | NOT_STARTED | Worker summaries are not re-checked against the workspace. |
| Swarm operations surface | PARTIAL | Claims, leases, events, messages, progress and kill switch are exposed; revisions and replans are not. |
| Multi-agent run controls | PARTIAL | Delegation depth and concurrency are configurable; the per-run chat opt-in is not. |
| Live subagent progress cards | PARTIAL | Child runs and their progress are persisted and readable; the live card rendering is not. |
| Live collaborative Kanban | IMPLEMENTED | The board (`crates/phoenix-storage/src/board.rs`, `phoenix board`) is the shared card surface. |
| Agent-to-Agent (A2A) messaging | PARTIAL | `crates/phoenix-a2a` and the durable inbox exist; the real peer transport is not. |
| Project workforce layer | PARTIAL | Projects, membership, locks and presence exist (`routes/projects.rs`); constitutions and ADR memory are not. |

## 3. Continuous execution harness, planners & loops

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Autonomous one-prompt planner | PARTIAL | `POST /api/goals/{id}/plan/generate` proposes a plan; it is not a general planner for any prompt. |
| Lifecycle directives | NOT_STARTED | Request intent is not evaluated once per user turn. |
| 8-dimension plan mode | NOT_STARTED | The plan validator checks structure, not the eight quality dimensions. |
| Mission hierarchy & work-queue DAG | PARTIAL | Goals, tasks and dependency edges exist; the macro hierarchy is not. |
| Continuous goal engine & integrity gate | PARTIAL | A goal's state and acceptance are persisted; the integrity gate is not. |
| Run acceptance evidence | PARTIAL | The review queue records an operator verdict and a reason; measured file readback, artifact digests and test results are not attached. |
| Ralph loop | NOT_STARTED | No test-driven self-healing loop. |
| Boulder checkpointing & safe durable replay | PARTIAL | Runs are recovered at startup and the worktree command isolates work; multi-session snapshots and crash-resume are not. |
| Effect journal & reconciliation console | IMPLEMENTED | crates/phoenix-storage/src/effects.rs records every call that can change something outside the process before it runs, accounts for it when it returns, and marks it unknown when the process died in between. GET /api/side-effects, GET /api/side-effects/summary and POST /api/side-effects/{id}/reconcile expose the journal, and phoenix effects {list,reconcile} drives it. Only a digest of the arguments is stored. |
| Mod kernel console | NOT_STARTED | No ordered policy chain console; the execpolicy is a per-command ruleset, not a mod kernel. |
| Multimodal | PARTIAL | `view_image` and image attachments exist; the T1→T2→T3 capability routing does not. |
| Subagents | PARTIAL | `delegate_to_*`, `spawn_subagent_to_*`, `list_subagents` and `collect_subagent` exist with a depth cap; the durable batch submission (`batch_task`/`batch_status`/`cancel_batch`) does not. |
| File uploads | PARTIAL | The API accepts uploads into thread-scoped paths; the all-or-nothing staging with `.upload-*.part` and sandbox sync is not. |
| Thread management | IMPLEMENTED | Branch, fork, resume, review, archive, unarchive, delete and owner isolation. |
| Peer network | NOT_STARTED | No cross-installation identity, discovery, pairing or delivery receipts. |
| Plan mode | IMPLEMENTED | The `update_plan` tool keeps the plan visible to the model and the operator. |
| Scheduled tasks | PARTIAL | `ThreadScheduledTaskRow` and the cron surface exist; the pre-flight wake gate, incident tracking and auto-pause do not. |
| Side effects | IMPLEMENTED | See the effect journal above: the pending effects of a recovered run are marked unknown and wait for a human verdict. |
| System monitor | IMPLEMENTED | `GET /api/system/vitals`, `/capabilities`, `/history`, `/alerts`, `/processes`, `/network/interfaces`. |
| War rooms | NOT_STARTED | No staged group deliberation with a quorum policy. |
| Teams | PARTIAL | Groups and swarms cover most of it; a team operations surface is not ported. |
| Companies | NOT_STARTED | No multi-tenant company OS. |
| Skills workshop | PARTIAL | The skill library, `skill_manage`, proposals and the curator exist; the static scan and the admin approve gate for the workshop are not. |
| Subagent batches | NOT_STARTED | See the subagent row. |
| Input polish | IMPLEMENTED | `POST /api/input-polish`. |
| Suggestions | IMPLEMENTED | `GET /api/suggestions/config` and the follow-up suggestion surface. |
| Ops integration | IMPLEMENTED | `/api/ops/{status,version,runtime,readiness,metrics,resources,advice,network}`. |
| Deliveries | NOT_STARTED | No idempotent run delivery receipts. |
| GitHub webhooks | IMPLEMENTED | POST /api/webhooks/github verifies the payload with the configured shared secret (HMAC-SHA256, constant-time comparison) before reading it, narrows the event to the configured list, and starts a turn in a new thread. The endpoint is closed while no secret is configured. |
| MCP tasks | PARTIAL | The MCP client and server exist; the durable lease-based task runtime does not. |
| Agent messages | IMPLEMENTED | `message_agent`, `agent_inbox`, `acknowledge_agent_message` and the durable inbox. |
| Assistants compat | NOT_STARTED | The OpenAI-compatible chat surface is `/v1/chat/completions`; the assistants API is not. |
| Goal contracts | PARTIAL | Goal rows and plans exist; a thread-level goal contract is not. |
| Goal integrity | NOT_STARTED | No integrity verification of a goal's completion claim. |
| Group coordination | PARTIAL | The group surface exists; the coordination panel and activity view are not. |
| Jobs | PARTIAL | Tasks are the job surface; a separate job record is not. |
| Features | IMPLEMENTED | `phoenix features` reports the configuration-driven capability state. |
| Predictive RSI | NOT_STARTED | No advisory forecast service or calibration metrics. |
| Capabilities | IMPLEMENTED | The capability mesh (`routes/capability_mesh.rs`, `phoenix-storage/src/capability.rs`) records evidence-backed capabilities. |
| Sentinel repair loop | PARTIAL | The sentinel repairs the memory store autonomously: it rebuilds a drifted full-text index, re-embeds the records whose vector came from a model that is no longer configured, expires the records that outlived their window, clears the working-memory slots that were never cleared, and retires the experiences that stopped working. It never invents a record and never deletes a live one. There is no human handoff queue. |
| Kibitzer metacognitive supervision | NOT_STARTED | No loop, thrash or prompt-drift detection. |
| Dynamic workflow plane | PARTIAL | The workflow surface (`routes/workflows.rs`) and the task DAG exist; intent perception, typed graph patches and saga compensation do not. |
| Workflow fork, dry run & templates | PARTIAL | Threads fork; a side-effect-free dry run and the `draft → verified → promoted` template gate do not. |
| Execution modes | PARTIAL | The swarm strategies are the execution modes; Alpha's seven paradigms are not declared. |
| Failure classification | NOT_STARTED | No `NodeFailureClass` taxonomy; run errors carry a free-form message. |
| Company OS | NOT_STARTED | See Companies. |
| Autonomous AI Software Enterprise | NOT_STARTED | No C-Suite hierarchy, RFC consensus or token treasury. |
| Nested groups | NOT_STARTED | The group model is single-parent. |
| Alpha-to-Alpha peer network | NOT_STARTED | See Peer network. |
| Free model gateways & fail-closed routing | PARTIAL | The router resolves a model or fails closed; the keyless free catalogue and health probes are not. |
| System One computer control | NOT_STARTED | No desktop control. |

## 4. Frontier cognitive intelligence & optimization

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Agentic Variation Operators (AVO) | NOT_STARTED | The evolution crate mutates candidates, but it is not an operator over prompts. |
| Mixture of Agents (MoA) | IMPLEMENTED | crates/phoenix-models/src/mixture.rs and the opt-in mixture tool ask the same question of every configured model and report each answer as a perspective. A model that could not answer is reported as a failed perspective with its reason, and secrets and private data are redacted before the answers are reported. |
| Epistemic belief evaluation | PARTIAL | The memory subsystem has a belief layer: a proposition the agent holds, with a confidence, the evidence that supports it, the evidence that contradicts it and the reason it was last revised. Beliefs are revised rather than overwritten - a contradicted belief becomes contested and keeps its history. Claiming a belief about a subject the agent already holds one about revises that belief rather than duplicating it, and the agent's own ledger is part of its context, with a contested belief marked as contested. The contradiction test is lexical and is documented as such. |
| Dreaming consolidation | NOT_STARTED | No idle consolidation of episodic traces into a semantic graph. |
| Strategic discipline council | NOT_STARTED | No multi-perspective council. |
| Quality council & evidence matrix | NOT_STARTED | No quality council. |
| Consequence simulation | PARTIAL | memory_consequence asks the memory what a proposed action would touch: the goals it carries, the procedures it has learned, the facts it would contradict, the experiences that failed with a similar action and the beliefs it would contest. It is a review, not a veto, and it says plainly when the memory knows nothing. Irreversible actions are still gated by policy rather than by the simulation. |
| System One decision models | NOT_STARTED | No typed `choice`/`score`/`noul` decision model. |
| Staged group deliberation (War Room) | NOT_STARTED | See War rooms. |
| Cross-agent taint screening | PARTIAL | Tool output and board messages are marked untrusted; there is no screening for instruction-override patterns. |
| Intelligence control plane | PARTIAL | `/api/ops/*` reports health and usage; the evidence ledger, journal integrity and replay reservoir are not. |

## 5. Code agentic core & developer tooling

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Pre-commit AST guardrail | PARTIAL | The syntax_guard module checks a write against the format its path names before it reaches the disk: JSON and TOML are parsed exactly and a broken file is refused. YAML and Python are reported as 
ot_checked rather than as a pass, because Phoenix cannot parse them here. |
| Git shadow checkpoints & 1-click rollback | IMPLEMENTED | `crates/phoenix-checkpoint` records the working tree on `refs/phoenix-checkpoints/<id>` without moving a branch or staging anything; `phoenix checkpoint {create,list,diff,restore}`, `/api/checkpoints` and the opt-in `checkpoint` tool drive it. A restore is held for an explicit approval. |
| Automated test & repair | NOT_STARTED | The agent may run tests through the shell tool; nothing parses the traceback and applies a fix. |
| Repository map AST generator | NOT_STARTED | No structural dependency map. |
| AST-grep search and rewrite | NOT_STARTED | `fs_grep` is a regular-expression search over file contents. |
| Repo twin inspection | NOT_STARTED | No shadow sandbox preview. |
| Hashline line-level editing | NOT_STARTED | `apply_patch` uses context hunks, not line hashes. |
| Sandboxed Python & Bash REPL | PARTIAL | `crates/phoenix-python` and the sandboxed shell exist; there is no persistent REPL session. |
| Visual artifact & UI verification | NOT_STARTED | No rendering of generated widgets. |

## 6. Security enclave & governance

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Astra security enclave & scoped credential vault | PARTIAL | The credential-request surface and the secrets policy exist; a per-tool scoped vault is not. |
| Smart command approval gate | IMPLEMENTED | The execpolicy risk heuristic, the approval flow, session grants and auto-review decide every shell call. |
| Emergency stop (Estop) | NOT_STARTED | A cancel stops a run; there is no global pause sentinel. |
| Trajectory flight recorder | IMPLEMENTED | Run events, tool lifecycle events and redacted payloads are persisted per run. |
| Universal artifact lineage | IMPLEMENTED | `crates/phoenix-storage/src/artifacts.rs` — SHA-256 digests chained per path, with `/api/artifacts` and `phoenix artifacts`. |
| Deterministic token budgeting & cost telemetry | IMPLEMENTED | The budget tracker is checked before every model and tool call; usage and cost are persisted per request and per run. |
| Deterministic security audit | IMPLEMENTED | `GET /api/security/audit` runs the local offline checks and reports findings with severity and evidence. |

## 7. Omnichannel messaging hub & integrations

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Nine channels | NOT_STARTED | No Telegram/Slack/Discord/… adapters. |
| Scheduled automations & blueprints | PARTIAL | Scheduled tasks exist; the blueprint library and the incident track do not. |
| OpenAI-compatible chat gateway | IMPLEMENTED | `POST /v1/chat/completions` serves the OpenAI-shaped contract. |
| GitHub webhook automations | IMPLEMENTED | POST /api/webhooks/github verifies the payload with the shared secret, narrows the event to the operator's list and starts a turn. |

## 8. Presentation layer: desktop & web UI

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| One-click Windows desktop app | NOT_STARTED | No desktop shell. |
| Next.js 15 web workspace | PARTIAL | `apps/web` is a served workspace with chat, threads, tasks, the review queue and the workforce panel; it is not the Next.js application. |
| Agent response workspace | PARTIAL | The transcript, tool output and run inspection exist; the diff pane, browser pane and Markdown export do not. |
| Workspace-aware lion companion | NOT_STARTED | — |
| Complete on-device chat history | NOT_STARTED | The browser keeps no archive. |
| Bot-led multi-bot projects | NOT_STARTED | — |
| Bot-scoped chats | NOT_STARTED | — |
| Projects tab | PARTIAL | The project surface exists in the API; the browser view does not. |
| Persistent project instructions | NOT_STARTED | — |
| Bot detail page | PARTIAL | The API reports the bot; the page does not exist. |
| Free local real-time voice | EXCLUDED | Voice is out of scope for the Phoenix runtime: it needs an audio capture and playback path that the local-first design does not carry. Recorded in `CODEX_PARITY_PROGRAM.md` §14.1 as an exclusion for the same reason. |
| Milo the lion companion | NOT_STARTED | — |
| Self-healing Windows startup | NOT_STARTED | The sandbox setup command prepares containment; there is no watchdog or tray. |
| Guarded GitHub source auto-update | NOT_STARTED | — |
| Interactive canvas & generative UI | NOT_STARTED | — |

## 9. Self-knowledge, durability & autonomous operations

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Self-tuning | NOT_STARTED | The skill curator archives stale skills on a schedule; nothing tunes the runtime itself. |
| Self-repair verification | NOT_STARTED | No repair loop. |
| Arena tournaments | NOT_STARTED | No bracket or judge. |
| War Room | NOT_STARTED | See War rooms. |
| External Alpha | NOT_STARTED | See Peer network. |
| Dashboard | PARTIAL | The console surface (`/api/console/*`) reports stats, runs, usage and insights. |
| Vitals & reliability view | IMPLEMENTED | `/api/system/vitals` and `/api/ops/reliability`. |
| Self-knowledge (self-inventory plane) | PARTIAL | `GET /api/intelligence/inventory` and the `capability` tool report the tools, the skills, the MCP servers, the models, the bots, the capabilities, the mounted plugins, the memory and the goals. A registry that could not be read reports `count: null`, never `0`. The eleven-registry protocol and the `list`/`describe`/`health` split for every registry are not complete. |
| Code index | IMPLEMENTED | The `code_index` tool answers a bounded symbol lookup: name, kind, signature, `path:line` and the one-line documentation above it. A function body is never returned. Rust, TypeScript, JavaScript, Python and Go are covered. |
| Cognitive memory | PARTIAL | `crates/phoenix-memory/` implements the full taxonomy in one record store: the five CoALA cognitive tiers, the time horizons, Alpha's content classes and the meta classes, each with its own retention, context weight and rules. The five structured tiers write their projection in the same transaction as the record. The owner-scoped filesystem store and its snapshots do not. |
| L1 capture observability | NOT_STARTED | — |
| Memory extraction health | PARTIAL | `GET /api/memory/health` and `phoenix memory health` report what the store captured and from where, how much of it has faded, whether the full-text index still matches the records, and whether the contradictions have been settled. The report names the problems it finds. A per-source extraction *rate* against an expected volume is not measured. |
| Coding-task repository memory | PARTIAL | The scope axis isolates a repository or a task from the workspace, and the record store keeps them apart; the automatic capture of a coding task's repository state is not. |
| L1 secret protection | PARTIAL | Tool payloads and transcripts are redacted before they are persisted, and a preference carries an explicit sensitivity and consent that are enforced on the read path; there is no dedicated secret-pattern pass over memory records. |
| Prospective reminders | PARTIAL | Prospective memory rows exist with their trigger and due time, and the `prospective` type is in the taxonomy; the "remind me to …" capture and its natural-language due time are not. |
| ReasoningBank | PARTIAL | The skill library records use and pins, and a procedure memory now carries measured wins and attempts: `record_procedure_outcome` moves its confidence on the evidence, and the `memory_outcome` tool reports it. |
| APEX executive control plane | NOT_STARTED | The evolution subsystem has a bounded decision cycle; there is no executive control plane over it. |
| Durable runtime | PARTIAL | Run recovery at startup and the queue are durable; connectivity as state and the per-effect `UNKNOWN` ledger are not. |
| Workflow fork, dry run & templates | PARTIAL | See section 3. |
| Failure classification | NOT_STARTED | See section 3. |
| Company OS | NOT_STARTED | See Companies. |
| Autonomous AI Software Enterprise | NOT_STARTED | See section 3. |
| Swarm modes | PARTIAL | Four strategies exist; Alpha's ten topologies are not. |
| Swarm worker types | PARTIAL | The scheduler, the subagent worker and the bot worker exist; the isolated coding worktree worker does not. |
| Subagent types | PARTIAL | Seven focus roles exist; the named deep-* subagent presets do not. |
| Memory subsystems | PARTIAL | The cognitive, working, procedural, prospective, affective, reflective and parametric tiers exist, and the shared/agent/workspace/project scopes isolate them; the dreaming, scenario, utility, fabric, fusion and wiki tiers do not. The dreaming pass exists and only links — it never removes or rewrites a record. The shared scope also has a consensus report: it groups the records by subject, says which statements several agents made and which they did not, and writes the divergences into the same conflict table the single-agent detector uses. |
| Alpha-to-Alpha peer network | NOT_STARTED | See Peer network. |
| Free model gateways & fail-closed routing | PARTIAL | See section 3. |
| System One computer control | NOT_STARTED | See section 3. |

## 10. Harness² (recursive harness improvement)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Immutable harness bundles | NOT_STARTED | The evolution crate stores candidate versions; they are not content-addressed bundles with a lineage. |
| Two bounded proposals | NOT_STARTED | — |
| Isolated probing | PARTIAL | `phoenix worktree` gives a candidate an isolated workspace. |
| Eight-question contrast | NOT_STARTED | — |
| Composition with baseline retention | PARTIAL | Promotion keeps the previous version so it can be restored. |
| Evidence-gated experience library | PARTIAL | The memory subsystem has an experience library: a situation, an action, an outcome and the runs that are the evidence. An experience is gated — one successful run is an anecdote, not a rule, and it may only be applied once it has enough supporting evidence. |
| Promotion ladder | PARTIAL | Candidate → approval → promote → rollback exists; the static-validation, probe, regression, shadow and canary rungs do not. |
| Atomic activation & one-step rollback | IMPLEMENTED | `phoenix evolution promote`/`rollback` with the previous version retained. |
| Budget enforcement | IMPLEMENTED | The evolution run is bounded by iterations, time, token and cost. |
| Production posture | PARTIAL | The subsystem is off until a target is named. |
| Kill switch | PARTIAL | The workforce fleet kill switch exists; no harness-specific switch does. |
| Harness Lab UI | NOT_STARTED | — |
| Experience library maintenance | PARTIAL | A maintenance pass retires the experiences that no longer have the evidence to be applied, disabling them rather than deleting them, and the sentinel runs it on its interval. |
| Adaptive recursion | NOT_STARTED | — |
| Bounded parallel exploration | NOT_STARTED | — |
| Cross-domain/cross-model transfer tests | NOT_STARTED | — |

## 11. Slash command system

Alpha exposes 454 slash commands over 15 categories. Phoenix's terminal interface answers a
much smaller set, and the difference is a scope decision rather than an oversight: the
commands are thin wrappers over subsystems, and Phoenix exposes the subsystems directly
through the CLI, the API and the `phoenix <noun>` commands. The `phoenix` subcommand list is
the operative surface; the TUI's `/` commands are a convenience over it.

| Alpha category | Phoenix status | Evidence and remaining work |
|---|---|---|
| Core / help | PARTIAL | `phoenix doctor`, `phoenix features`, `phoenix --help`. `/commands` does not exist. |
| Mission / goal | PARTIAL | `phoenix` goals are API-only; there is no goal command family. |
| Agent management | PARTIAL | Delegation and subagent listing exist as tools; there is no `/agent` family. |
| Swarm | PARTIAL | Swarms are API-only. |
| Research | PARTIAL | The `deep_research` tool exists; there is no `/research` family. |
| Memory | IMPLEMENTED | `phoenix memory {types,list,recall,overview,preferences,graph,conflicts,resolve,consolidate,decay,reinforce,outcome,summarize,benchmark,backup,restore,export,import,pending,approve,reject}` plus the `memory_read`/`memory_write`/`memory_forget`/`memory_outcome`/`memory_preference` tools and the `/api/memory/*` routes. |
| Security | PARTIAL | `phoenix sandbox`, `phoenix execpolicy`, `/api/security/audit`. |
| Planning | PARTIAL | The `update_plan` tool. |
| Verification | PARTIAL | The review queue and `phoenix exec --review`. |
| Context | PARTIAL | Compaction and the context fragments. |
| Runtime | PARTIAL | `phoenix doctor`, `/api/ops/*`. |
| Code / Git | PARTIAL | `phoenix worktree`, `phoenix apply`. |
| Model | IMPLEMENTED | `phoenix models`. |
| Workflow | PARTIAL | The workflow API. |
| Autonomy / APEX | PARTIAL | `phoenix evolution`; no `/apex` family. |
| Browser | NOT_STARTED | No browser automation. |
| Computer | NOT_STARTED | No desktop control. |
| Knowledge | PARTIAL | The memory and skill surfaces. |
| Experience | NOT_STARTED | — |
| Consensus / Negotiation | PARTIAL | The shared memory scope has a consensus report: it groups the records by subject, says which statements several agents made and which they did not, and records the divergences as conflicts the operator resolves. The agents do not negotiate with each other, and the comparison is lexical rather than model-based. |
| Teamwork | PARTIAL | The board, the inbox and the swarm message plane. |
| Session | PARTIAL | `phoenix threads`, `phoenix queue`, `phoenix trace`, `phoenix exec --resume/--fork`. |
| Skills | IMPLEMENTED | `phoenix skills` and the `skill`/`skill_manage` tools. |
| MCP | IMPLEMENTED | `phoenix mcp {list,refresh,resources,call}`. |
| Self-healing | PARTIAL | The memory subsystem heals itself: the sentinel rebuilds a drifted full-text index, re-embeds the records whose vector came from a model that is no longer configured, expires the records that outlived their window, clears the working-memory slots that were never cleared, and retires the experiences that stopped working. It repairs the memory, not the agent: a run that fails is classified, not retried into a loop. |
| World | NOT_STARTED | — |

## 12. Memory systems (advanced)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| DeerMem (L1) | PARTIAL | Phoenix memory is a SQLite store with an FTS5 full-text index and a vector index, fused with reciprocal rank fusion; the file-based store and its staleness propagation do not. |
| Cognitive memory | PARTIAL | The tiers exist, are written as one transactional record plus projection, and are consolidated into each other; the owner-scoped filesystem store and its snapshots do not. |
| Episodic memory | PARTIAL | Episodic records exist with their trace, their strength and their salience, and the consolidation pipeline distils strong ones into facts with `derived_from` edges; parent linking does not. |
| Semantic graph | PARTIAL | Semantic records exist with a subject, a predicate and a confidence, a typed and weighted knowledge graph links them, contradictions are detected and surfaced for the operator to resolve, and an Ebbinghaus decay curve fades a record that is not used; automatic conflict reconciliation does not. |
| Procedural skill memory | PARTIAL | The skill library records proposals, revisions, pins and usage, and a procedure memory now carries measured wins and attempts that move its confidence; strength-based ranking is not. |
| Working memory | IMPLEMENTED | The working tier is stored, bounded and keyed, and a keyed slot is overwritten in place. |
| Affective memory | PARTIAL | Every record carries a valence and an arousal, the model judges the tone of what it writes, and a strongly felt record fades more slowly than a flat one; there is no sentiment extraction over the conversation. |
| Codebase memory | NOT_STARTED | See Code index. |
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
| APEX executive control plane | NOT_STARTED | See section 9. |
| APEX agent roles | NOT_STARTED | The focus roles are not APEX roles. |
| APEX agent factory | PARTIAL | Subagent spawning exists; the lifecycle and refusal tracking do not. |
| APEX auto-acceptance | PARTIAL | The operator review queue is the acceptance gate. |
| APEX locking | NOT_STARTED | — |
| APEX strategy | NOT_STARTED | — |
| Autonomous upkeep | PARTIAL | The skill curator is an upkeep pass. |
| APEX invariants | NOT_STARTED | — |
| RSI (recursive self-improvement) | NOT_STARTED | See Predictive RSI. |
| Self-improvement verification | PARTIAL | The evolution gate compares against a baseline dataset. |
| Self-tuning | NOT_STARTED | See section 9. |
| Self-repair verification | NOT_STARTED | See section 9. |
| Sentinel repair loop | NOT_STARTED | See section 3. |
| Kibitzer metacognitive supervision | NOT_STARTED | See section 3. |

## 14. Additional subsystems

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Arena tournaments | NOT_STARTED | See section 9. |
| AVO | NOT_STARTED | See section 4. |
| Capability mesh | IMPLEMENTED | `crates/phoenix-storage/src/capability.rs`, `routes/capability_mesh.rs`. |
| Company OS | NOT_STARTED | — |
| Autonomous AI Software Enterprise | NOT_STARTED | — |
| Mod kernel | NOT_STARTED | — |
| Multimodal | PARTIAL | See section 3. |
| Execution modes | PARTIAL | See section 3. |
| War rooms | NOT_STARTED | — |
| Teams | PARTIAL | See section 3. |
| Companies | NOT_STARTED | — |
| Skills workshop | PARTIAL | See section 3. |
| Subagent batches | NOT_STARTED | — |
| Input polish | IMPLEMENTED | `POST /api/input-polish`. |
| Suggestions | IMPLEMENTED | `/api/suggestions/*`. |
| Ops integration | IMPLEMENTED | `/api/ops/*`. |
| Deliveries | NOT_STARTED | — |
| GitHub webhooks | IMPLEMENTED | The payload is verified with the configured shared secret before it is read, the event is narrowed to the operator's list, and the turn runs in the configured workspace. |
| MCP tasks | PARTIAL | See section 3. |
| Agent messages | IMPLEMENTED | The message plane and the inbox. |
| Assistants compat | NOT_STARTED | — |
| Goal contracts | PARTIAL | See section 3. |
| Goal integrity | NOT_STARTED | — |
| Group coordination | PARTIAL | See section 3. |
| Jobs | PARTIAL | See section 3. |
| Features | IMPLEMENTED | `phoenix features`. |
| Predictive RSI | NOT_STARTED | — |
| Capabilities | IMPLEMENTED | The capability mesh. |
| Dashboard | PARTIAL | See section 9. |
| Vitals & reliability | IMPLEMENTED | `/api/system/vitals`, `/api/ops/reliability`. |
| File uploads | PARTIAL | See section 3. |
| Thread management | IMPLEMENTED | The thread surface. |
| Plan mode | IMPLEMENTED | The `update_plan` tool. |
| Scheduled tasks | PARTIAL | See section 3. |
| Side effects | IMPLEMENTED | The journal records a call before it runs, accounts for it when it returns, and marks it unknown when the process died in between. phoenix effects {list,reconcile} and /api/side-effects record and read the verdicts. |
| System monitor | IMPLEMENTED | The system vitals surface. |
| Peer network | NOT_STARTED | — |
| Self-healing Windows startup | NOT_STARTED | — |
| Guarded GitHub source auto-update | NOT_STARTED | — |

## 15. Engine subsystems (deep dive)

| Alpha feature | Phoenix status | Evidence and remaining work |
|---|---|---|
| Experts | NOT_STARTED | The focus roles are not an expert panel. |
| Guardrails | PARTIAL | The tool policy, the execpolicy and the hooks are the guardrail layer; there is no risk-class provider plug-in point. |
| Learning | PARTIAL | The staged background review and the skill proposal queue exist; a deferred review queue does not. |
| Metacognition | NOT_STARTED | — |
| Metacompiler | NOT_STARTED | — |
| Orchestrator | PARTIAL | `crates/phoenix-orchestrator` with the flow expressions and the swarm runtime. |
| Perpetual daemon | PARTIAL | The server drains work on shutdown; there is no heartbeat discovery or consolidation loop. |
| Protocols | PARTIAL | A2A and MCP exist; the MCP task protocol does not. |
| Reflection | PARTIAL | The post-turn learning review is a reflection pass. |
| 140 native tools | PARTIAL | Phoenix ships the tool set listed in `phoenix features`; the catalogue is smaller and every tool is policy-gated. |
| MCP extensions | IMPLEMENTED | The MCP client exposes `mcp.<server>.<tool>` tools and the Phoenix-hosted server speaks the protocol. |
| 24 public skills | PARTIAL | The skill loader discovers any `SKILL.md`; the bundled catalogue is not shipped. |
| Custom skills | IMPLEMENTED | A skill is a directory with a `SKILL.md`; a project can add its own. |
| Plugin system | PARTIAL | The linked plugin kernel with manifests, grants and teardown exists; third-party middleware and router plugins do not. |
| CLI extension management | NOT_STARTED | `phoenix plugins` lists the linked plugins; there is no install/upgrade/enable/disable. |
| Docker Compose | NOT_STARTED | — |
| Windows desktop app | NOT_STARTED | — |
| Bare metal dev mode | NOT_STARTED | — |
| Kubernetes deployment | NOT_STARTED | — |
| Single ingress | NOT_STARTED | The local server binds loopback only. |
| Health checks | IMPLEMENTED | `/api/health` and `/api/ops/readiness`. |
| CI/CD | PARTIAL | `cargo test --workspace` is the gate. |

---

## Counting the port

| Status | Count |
|---|---|
| IMPLEMENTED | 55 |
| PARTIAL | 112 |
| NOT_STARTED | 126 |
| EXCLUDED | 1 |

The `PARTIAL` rows are the plan: each one names the behaviour that is missing, so a slice can
be scoped from the table alone. The `NOT_STARTED` rows that carry the most weight are the
ones Alpha uses as its differentiators rather than its plumbing: the effect journal, the git
shadow checkpoints, the code index, the arena tournaments, the war rooms, the peer network,
the GitHub webhook automations and the memory subsystems that Phoenix does not yet carry.
