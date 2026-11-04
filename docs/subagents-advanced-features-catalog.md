# Phoenix Subagents — Advanced Feature Catalog (research-grounded)

> Goal: every advanced subagent / multi-agent feature found across the field
> (Anthropic, OpenAI Agents SDK, Microsoft/Azure, LangGraph, AutoGen/AG2,
> CrewAI, Google ADK, and the academic MAS taxonomy), classified by:
> 1. **Already covered** by `crates/plugins/delegation/phoenix-subagents` today.
> 2. **Net-new** — the advanced features to implement in reusable + plugin form.
> 3. The exact Phoenix extension point each plugs into.
>
> Source basis: Anthropic "Building effective agents" (workflow types), Andrew
> Ng agentic design patterns (Reflection / Tool Use / Planning / Multi-agent
> Collaboration), AutoGen (GroupChat, swarm, critic), LangGraph (Supervisor,
> hierarchical, swarm, checkpointing), CrewAI (Crews, Flows, hierarchical
> process), OpenAI Agents SDK (Handoffs, agents-as-tools, guardrails, sessions,
> tracing, HITL), Google ADK (Sequential/Parallel/Loop, Sub-Agents), and the
> MAS literature (debate, voting, blackboard, negotiation, contract net).

---

## 0. How Phoenix already models features (the integration substrate)

`phoenix-subagents` exposes these **reusable + plugin** extension points:

| Extension point | Trait/port | Built-ins today | Contribution plugin |
|---|---|---|---|
| Presets | `SubagentPresetProvider` | 7 | `SubagentPresetContributionPlugin` |
| Roles | `SpecialistRoleProvider` | 7 | `SubagentRoleContributionPlugin` |
| Strategies | `DelegationStrategy` | delegate, transfer, spawn, batch | `SubagentStrategyContributionPlugin` |
| Planner | `SubagentPlanner` | `KeywordPanelPlanner` | `SubagentPlannerContributionPlugin` |
| Workflow patterns | `WorkflowPattern` (in `WorkflowRegistry`) | **15 patterns** | (register into `WorkflowStrategy` registry) |
| Verifiers | `SubagentVerifier` | evidence, schema, chain | `SubagentVerifierContributionPlugin` |
| Recovery | `SubagentRecovery` | store | `SubagentRecoveryContributionPlugin` |
| Executor | `SubagentExecutor` | `ClosureExecutor` | `SubagentExecutorContributionPlugin` |
| Collector | `SubagentResultCollector` | durable | `SubagentCollectorContributionPlugin` |
| Runtime / tools | `SubagentRuntime` | `delegate_task`, `list_subagents` | `SubagentRuntimePlugin` |

State machine: 12 states (`created→…→closed`). Budgets: 5 narrowing-only axes.
Lineage: depth-budgeted cascade tree. Store: in-memory + SurrealDB. Events: 13
journal kinds. This is the floor, not the ceiling — every net-new feature below
rides one of these ports or adds a sibling registry following the same
fail-closed, pointer-equal, owner-scoped discipline.

---

## 1. ALREADY COVERED by Phoenix `phoenix-subagents`

These exist today as built-in patterns / strategies / roles. Listed so the
implementation plan does not duplicate them.

| Feature | Phoenix equivalent | Origin pattern |
|---|---|---|
| Sequential pipeline / prompt chaining | `SequentialPipeline` | Anthropic prompt chaining |
| Parallel fan-out / sectioning | `ParallelFanOut` | Anthropic parallelization (sectioning) |
| Map-reduce | `MapReduce` | field pattern |
| Routing / triage classifier | `RouterPattern` | Anthropic routing |
| Orchestrator–workers (dynamic decomposition) | `OrchestratorWorkers` | Anthropic orchestrator-workers |
| Evaluator–optimizer loop | `EvaluatorOptimizer` | Anthropic evaluator-optimizer |
| Plan-and-execute | `PlanExecute` | field planning pattern |
| Hierarchical teams | `HierarchicalTeams` | hierarchical orchestration |
| Handoff chain | `HandoffChain` | OpenAI handoff (sequential) |
| Blackboard (shared-memory solve) | `Blackboard` | MAS blackboard |
| Goal DAG | `DagWorkflow` | swarm goal DAG |
| Debate | `Debate` | MAS debate |
| Voting ensemble | `Voting` | Anthropic parallelization (voting) |
| Reflexion (self-reflect + retry) | `Reflexion` | Reflexion paper |
| Arena (pairwise judge) | `Arena` | arena judging |
| 7 specialist roles + 7 presets | `BuiltInRoles` / `BuiltInPresets` | role specialization |

---

## 2. NET-NEW ADVANCED FEATURES (the implementation backlog)

Each is a candidate contribution to an existing registry or a new sibling
registry, delivered as a plugin.

### 2.1 Topology / orchestration (NEW shapes)
| # | Feature | What it does | Phoenix extension point | Maps to |
|---|---|---|---|---|
| T1 | **Dynamic Workflow Area** | Define a workflow DAG *at spawn time* from a `WorkflowSpec` (nodes + `depends_on` + retries + on-error), not hardcoded. | new `WorkflowPattern` `dynamic` registered in `WorkflowRegistry` | ADK sub-agents, orchestrator-workers dynamic |
| T2 | **Supervisor** | A manager agent routes a task to a worker and collects; explicit control node vs. autonomous workers. | `WorkflowPattern` `supervisor` | LangGraph supervisor, Azure supervisor |
| T3 | **Swarm (dynamic role assignment)** | Workers pick up tasks from a shared pool based on availability/capability; membership fluid. | `WorkflowPattern` `swarm` | LangGraph swarm, AutoGen swarm |
| T4 | **Group Chat / Round-robin conversation** | N peers converse in a managed turn order until consensus or max rounds. | `WorkflowPattern` `group_chat` | AutoGen GroupChat, ADK LoopAgent |
| T5 | **Mediator / Coordinator** | A neutral coordinator brokers tasks and resolves conflicts between peers. | `WorkflowPattern` `mediator` | MAS mediator |
| T6 | **Contract Net / Task Auction** | Manager announces a task; workers bid; manager awards to best bidder. | `WorkflowPattern` `contract_net` + auction role | MAS contract net |
| T7 | **Market / Agora (token/bid economy)** | Agents exchange tasks for credits; price discovery selects workers. | `WorkflowPattern` `market` | Agora / market-based MAS |
| T8 | **Negotiation** | Agents negotiate parameters/results (e.g., merge conflicting edits) to agreement. | `WorkflowPattern` `negotiation` | MAS negotiation |
| T9 | **LoopAgent (iterate-to-condition)** | Repeat a sub-flow until a guard/threshold passes (e.g., critic ≥ 7/10). | `WorkflowPattern` `loop` | Google ADK LoopAgent |
| T10 | **Sequential/Parallel *deterministic* agents** | Compose agents as explicit, non-LLM-stepped pipelines (ADK SequentialAgent/ParallelAgent). | `WorkflowPattern` `sequential`/`parallel` (deterministic variant) | Google ADK |

### 2.2 Deliberation / agreement (NEW quality mechanisms)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| D1 | **Self-consistency voting** | Sample a task K times, take majority/most-frequent answer. | `WorkflowPattern` / `VerifierChain` variant | Anthropic voting + self-consistency |
| D2 | **Panel / Jury judging** | Independent judges score candidates; aggregate (mean, trimmed mean). | `WorkflowPattern` `panel`, or `Verifier` | panel judging, Arena |
| D3 | **Critic / Reward-model grading** | A critic rates output 0–10; below bar → rewrite (ties to evaluator-optimizer). | `SubagentVerifier` contribution `critic` | Reflexion, evaluator-optimizer |
| D4 | **Confidence-weighted debate** | Debate where each agent's confidence weights its vote; experience memory reweights. | `WorkflowPattern` `debate` upgrade | R2-MAD (arXiv:2609.03619) |
| D5 | **Consensus / majority gate** | Workflow proceeds only when ≥ threshold of agents agree. | `WorkflowPattern` `consensus` | consensus MAS |

### 2.3 Control / safety (NEW governance)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| C1 | **Input Guardrails** | Screen the incoming goal/prompt for policy/safety before spawn. | `SubagentVerifier`-style gate on the spawn path | OpenAI guardrails, Anthropic poka-yoke |
| C2 | **Output Guardrails** | Validate/redact the child's result before promotion (`verifying` state). | `SubagentVerifier` contribution `output_guardrail` | OpenAI guardrails |
| C3 | **Human-in-the-loop / approval gate** | Pause a run at a step for human sign-off (resume on approve). | `SubagentState::Paused` + `ApprovalRepository` hook | OpenAI HITL, LangGraph HITL |
| C4 | **Agents-as-tools** | A subagent is exposed *as a tool* to the parent (tool-call boundary, not spawn). | `SubagentExecutor`/`DelegateTaskTool` variant | OpenAI agents-as-tools |
| C5 | **Control Plane (groups)** | Group-level pause/resume/cancel/inspect for batches & workflows (the `group` tag exists; no surface yet). | new `SubagentControlPlane` service + `control_subagents` tool (plugin) | batch control, Azure control |
| C6 | **Kill-switch / fleet pause** | Global durable halt of all live runs. | runtime `cancel_cascade` + a `kill_switch` table (exists in storage layer) | swarm kill switch |

### 2.4 Planning (NEW planning shapes)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| P1 | **Hierarchical planning** | Decompose goal → sub-goals → atomic tasks, each delegated. | `WorkflowPattern` `hierarchical` (exists) extended to arbitrary depth | hierarchical orchestration |
| P2 | **ReAct / interleaved think-act** | Single agent alternates reasoning + tool calls until done. | default executor loop (`delegate`) | ReAct |
| P3 | **Goal-DAG execution with checkpoints** | DAG with per-node leases, retries, resume. | `DagWorkflow` (exists) + durable checkpoint | swarm DAG runtime |
| P4 | **Dynamic decomposition** | Orchestrator decides sub-task split at runtime (already `OrchestratorWorkers`); add cost/time budget steering. | `WorkflowPattern` upgrade | orchestrator-workers |

### 2.5 Memory / state (NEW persistence & sharing)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| M1 | **Durable checkpointing / resume** | Persist intermediate state; resume from last checkpoint after crash. | `SubagentRecovery` (exists) extended to mid-run checkpoints | LangGraph checkpointing, Magentic ledger |
| M2 | **Shared session/blackboard state** | Cross-agent scratch space (eXperience memory for debate reweight). | new `SharedState` service (plugin) | ADK session state, blackboard |
| M3 | **Experience / long-term memory** | Agents recall prior runs' lessons to improve future routing. | `phoenix-memory` bridge + `SubagentExtension` | R2-MAD experience memory |
| M4 | **Event ledger / tracing** | Full observability: every call, token, tool, handoff traced. | `EventSink` (exists: 13 events) extended to tracing spans | OpenAI tracing, LangGraph |

### 2.6 Execution infrastructure (NEW runtimes)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| E1 | **Sandbox agents** | Each child runs in an isolated sandbox (worktree/container). | `SubagentExecutor` contribution `sandbox` | OpenAI sandbox agents, Anthropic sandbox |
| E2 | **Code-execution agent** | Agent writes + runs code, observes output (AutoGen-style). | `SubagentExecutor` contribution `code_exec` | AutoGen code execution |
| E3 | **Real-time / streaming agents** | Low-latency voice/streaming agent loop. | `SubagentExecutor` contribution `realtime` | OpenAI realtime agents |
| E4 | **Event-driven runtime** | Agents react to events/topics (pub-sub) instead of a fixed loop. | new `EventBus` service (plugin) | AutoGen event-driven runtime |

### 2.7 Lifecycle / resilience (NEW robustness)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| L1 | **Retry with backoff** | Auto-retry transient failures up to N times. | `SubagentRecovery` + `RetryPolicy` | resilient orchestration |
| L2 | **Budget/expiry settlement** | Settle a workflow when wall-clock/token/cost budget is exhausted. | `Budget` (exists) + workflow settle | swarm settling |
| L3 | **Partial-result salvage** | On failure, return completed child results, not all-or-nothing. | `DurableResultCollector` | resilient fan-out |
| L4 | **Priority / preemption** | Higher-priority runs preempt lower-priority live runs. | runtime concurrency permit upgrade | scheduler |

### 2.8 Role / society (NEW specialist economies)
| # | Feature | What it does | Extension point | Maps to |
|---|---|---|---|---|
| R1 | **Crews (role-playing society)** | A crew = role-defined agents + a process (sequential/consensual/auto/hierarchical). | `Scenario` + `RoleSpec` registry | CrewAI Crews |
| R2 | **Flows (event-driven DAG of agents)** | Event-trigger graph connecting agents + tools. | `WorkflowPattern` deterministic DAG | CrewAI Flows |
| R3 | **Specialist panel** | Pool of same-purpose specialists; planner routes by strength. | `KeywordPanelPlanner` (exists) extended | panel routing |
| R4 | **Translator / summarizer / reducer roles** | Purpose-built roles for synthesis steps. | `RoleSpec` + `Preset` contributions | workflow reducer roles |

---

## 3. Consolidated "EVERY POSSIBLE FEATURE" master list (flat)

1. Prompt chaining / sequential pipeline ✅
2. Routing / triage classifier ✅
3. Parallel fan-out (sectioning) ✅
4. Voting ensemble ✅
5. Orchestrator–workers (dynamic) ✅
6. Evaluator–optimizer loop ✅
7. Plan-and-execute ✅
8. Hierarchical teams ✅
9. Handoff chain ✅
10. Blackboard ✅
11. Goal DAG ✅
12. Debate ✅ (→ upgrade: confidence-weighted D4)
13. Voting (simple) ✅ (→ self-consistency D1)
14. Reflexion ✅
15. Arena ✅
16. 7 roles + 7 presets ✅
17. **Dynamic workflow area (T1)** ❌ NEW
18. **Supervisor (T2)** ❌ NEW
19. **Swarm dynamic role assignment (T3)** ❌ NEW
20. **Group chat / round-robin (T4)** ❌ NEW
21. **Mediator / coordinator (T5)** ❌ NEW
22. **Contract net / auction (T6)** ❌ NEW
23. **Market / Agora economy (T7)** ❌ NEW
24. **Negotiation (T8)** ❌ NEW
25. **LoopAgent iterate-to-condition (T9)** ❌ NEW
26. **Deterministic sequential/parallel agents (T10)** ❌ NEW
27. **Self-consistency voting (D1)** ❌ NEW
28. **Panel / jury judging (D2)** ❌ NEW
29. **Critic / reward grading (D3)** ❌ NEW
30. **Confidence-weighted debate (D4)** ❌ NEW
31. **Consensus / majority gate (D5)** ❌ NEW
32. **Input guardrails (C1)** ❌ NEW
33. **Output guardrails (C2)** ❌ NEW
34. **Human-in-the-loop approval (C3)** ❌ NEW
35. **Agents-as-tools (C4)** ❌ NEW
36. **Control plane / groups (C5)** ❌ NEW
37. **Kill-switch / fleet pause (C6)** ❌ NEW
38. ReAct think-act loop ✅ (default executor)
39. **Durable checkpointing (M1)** ❌ NEW
40. **Shared session/blackboard state (M2)** ❌ NEW
41. **Experience / long-term memory (M3)** ❌ NEW
42. **Tracing / event ledger (M4)** ❌ NEW (partial via events)
43. **Sandbox agents (E1)** ❌ NEW
44. **Code-execution agent (E2)** ❌ NEW
45. **Real-time / streaming agents (E3)** ❌ NEW
46. **Event-driven runtime (E4)** ❌ NEW
47. **Retry with backoff (L1)** ❌ NEW
48. **Budget settlement (L2)** ❌ NEW (partial)
49. **Partial-result salvage (L3)** ❌ NEW
50. **Priority / preemption (L4)** ❌ NEW
51. **Crews society (R1)** ❌ NEW
52. **Flows event-driven DAG (R2)** ❌ NEW
53. **Specialist panel routing (R3)** ❌ NEW (partial)
54. **Translator/summarizer/reducer roles (R4)** ❌ NEW

---

## 4. Recommended implementation order (reusable + plugin)

1. **Wave 1 — highest leverage, smallest surface**
   - **T1 Dynamic Workflow Area** + **C5 Control Plane** + **Scenarios/Registry** (R1/R2 as scenarios). These match the user's explicit asks ("dynamic workflow area") and reuse `WorkflowRegistry` + `SpawnRequest.group`.
2. **Wave 2 — topologies**
   - T2 Supervisor, T3 Swarm, T4 Group Chat, T9 LoopAgent (all as `WorkflowPattern` contributions).
3. **Wave 3 — governance & safety**
   - C1/C2 Guardrails (as `SubagentVerifier` contributions), C3 HITL/approval, C4 Agents-as-tools, C6 Kill-switch.
4. **Wave 4 — deliberation & memory**
   - D1–D5 deliberation upgrades, M1–M4 memory/tracing, M3 experience memory.
5. **Wave 5 — execution infra & resilience**
   - E1–E4 executors, L1–L4 resilience, R3/R4 role economy.

Every item ships as a `Subagent*ContributionPlugin` (or a new sibling registry
following `TypedRegistry`) so it inherits fail-closed registration, owner
scoping, and the plugin host's grant/permission model — exactly the format the
existing crate already uses.

---

## 5. Wave 5 — Net-new advanced patterns from latest framework research (2025-2026)

Wave 5 adds 10 genuinely new patterns discovered through research into the
latest AI agent frameworks (Microsoft Agent Framework, A2A protocol,
CrewAI Flows/Mem0, OpenAI Agents SDK, Google ADK, LangGraph state graphs).
Each ships as a `WorkflowPattern` + `SubagentMode` variant, registered in
the existing `WorkflowRegistry` and selectable via `SubagentsConfig.advanced_modes`.

Total pattern count is now **15 builtins + 31 advanced = 46 patterns**.

| # | Mode | Pattern name | What it does | Inspired by |
|---|---|---|---|---|
| W5-1 | `battle_royale` | `BattleRoyale` | Large-scale multi-round elimination tournament. A field of up to 100+ agents competes; each round a judge scores and eliminates the bottom fraction. Survivors advance until one champion remains. Distinct from the built-in `Arena` (single-pass small-scale scoring). | User request: "arena battle mode 100 agents fight together" |
| W5-2 | `a2a_handoff` | `A2AHandoff` | Agent-to-Agent protocol handoff. Agents announce capabilities via "agent cards"; a router selects the best agent; agents hand off to peers via structured protocol messages. Peer-to-peer delegation without a central orchestrator. | Google A2A protocol, agentgateway |
| W5-3 | `crew_flow` | `CrewFlow` | Event-driven state machine. The workflow progresses through named states; transitions are decided by a control-plane child that evaluates the current state and latest output. Enables conditional branching, loops, and early termination — not just linear pipelines. | CrewAI Flows, LangGraph state graphs |
| W5-4 | `mem0_memory` | `Mem0Memory` | Persistent cross-run memory layer. Before the worker runs, relevant facts are recalled from a durable `Arc<RwLock<Vec<MemoryFact>>>` store; after execution, new facts are extracted and persisted with upsert semantics. Unlike `RetrievalMemory` (per-run), this survives across workflow invocations. | Mem0 persistent memory, CrewAI Mem0 integration |
| W5-5 | `guardrail_filter` | `GuardrailFilter` | Input validation before and output filtering after child execution. Input guardrail can refuse unsafe tasks; output guardrail triggers fix-up attempts when the result violates policy. | OpenAI Agents SDK guardrails |
| W5-6 | `evolutionary_search` | `EvolutionarySearch` | Genetic algorithm optimization. Initialize a population of candidate solutions, evaluate fitness via a judge, select elites, crossover + mutation to produce the next generation. After N generations, the fittest individual wins. | Evolutionary/genetic algorithms in MAS |
| W5-7 | `tournament_debate` | `TournamentDebate` | Bracketed single-elimination debate tournament. Agents are paired off; each pair debates and a judge declares a winner. Winners advance through brackets until a champion emerges. Different from built-in `Debate` (all agents debate together). | Tournament bracket systems, MAS debate variants |
| W5-8 | `agent_trace` | `AgentTrace` | OpenTelemetry-style tracing wrapper. Opens a span before execution, records metrics (token estimates, quality scores) after, and attaches observability metadata to the route report. Transparent — passes the goal through to the worker. | OpenTelemetry, OpenAI Agents SDK tracing |
| W5-9 | `quorum_voting` | `QuorumVoting` | Byzantine-fault-tolerant quorum voting. From 3f+1 agents, a result is accepted only if 2f+1 agents agree (clustered by a judge). Tolerates up to f faulty agents. Stricter than the built-in `Voting` (simple majority). | Byzantine fault tolerance, PBFT, MAS consensus |
| W5-10 | `speculative_execution` | `SpeculativeExecution` | Run multiple speculative branches concurrently (via sequential gate), verify each, and commit the first that passes. Remaining branches are discarded. Inspired by CPU speculative execution. | CPU speculative execution, OpenAI parallel tool calling |

### Pattern parameters reference

| Pattern | Parameters |
|---|---|
| `battle_royale` | `population` (usize, default 16), `elimination_rate` (f64, default 0.5), `judge_preset` (str, default "reviewer"), `contestant_presets` (array of str) |
| `a2a_handoff` | `agent_cards` (array of {id, capabilities, preset}), `max_handoffs` (usize, default 6) |
| `crew_flow` | `states` (array of str), `initial_state` (str), `terminal_states` (array of str), `max_transitions` (usize, default 10) |
| `mem0_memory` | `memory_preset` (str, default "researcher"), `max_facts` (usize, default 100) |
| `guardrail_filter` | `guardrail_preset` (str, default "reviewer"), `max_fix_attempts` (usize, default 2) |
| `evolutionary_search` | `population` (usize, default 8), `generations` (usize, default 3), `elite_fraction` (f64, default 0.3), `judge_preset` (str, default "reviewer") |
| `tournament_debate` | `participants` (usize, default 8), `judge_preset` (str, default "reviewer"), `debate_preset` (str, default "researcher") |
| `agent_trace` | `service_name` (str, default "phoenix-subagents"), `trace_preset` (str, default "planner") |
| `quorum_voting` | `agents` (usize, default 4), `faulty_tolerance` (usize, default 1), `judge_preset` (str, default "reviewer") |
| `speculative_execution` | `branches` (usize, default 3), `verifier_preset` (str, default "reviewer"), `branch_presets` (array of str) |

### SubagentMode variants (complete list — 31 explicit + Minimal + All)

```
DynamicWorkflow, Supervisor, Swarm, GroupChat, Loop, Negotiation, SelfRefine,
Guardrail, SharedMemory, HumanApproval, ControlPlane, SessionHandoff,
RetrievalMemory, MemoryCompaction, CodeExecution, WorktreeIsolation,
CircuitBreaker, DeadLetterReplay, SelfConsistency, TreeOfThought, MultiCritic,
BattleRoyale, A2AHandoff, CrewFlow, Mem0Memory, GuardrailFilter,
EvolutionarySearch, TournamentDebate, AgentTrace, QuorumVoting,
SpeculativeExecution
```
