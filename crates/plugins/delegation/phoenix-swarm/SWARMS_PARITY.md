# Phoenix Swarms — full feature port of kyegomez/swarms

Crate: **`phoenix-swarms`** (`crates/compat/delegation/phoenix-swarms`), worktree branch `feature/swarms-full-parity`.

This is a ground-up Rust recreation of the [kyegomez/swarms](https://github.com/kyegomez/swarms)
multi-agent orchestration library, embedded in Phoenix. **No existing crate or feature was
removed or modified** — the new crate only adds the orchestration surface and wires execution
through Phoenix's `ModelRouter` (feature `router`) and SurrealDB (feature `surrealdb`).

Status: `cargo test -p phoenix-swarms` → **63 tests, 0 failures**; `cargo check` green for
`--no-default-features`, `surrealdb+router`, `server+http`, and the default set.

---

## 1. Core layer

| Module | Port of | Highlights |
| --- | --- | --- |
| `agent.rs` | `structs/agent.py` | `SwarmAgent` + builder: system prompt assembly, fallback-model chain with per-model retries, tool loop (record calls → execute with retries → flush results), stopping conditions (token/any/custom), dynamic temperature, loop interval, autonomous `max_loops = 0` plan→execute→summarize loop, context compression at a usage threshold, RAG retrieval from long-term memory, autosave to the durable store, `run` / `run_shared` (swarm entry) / `run_structured` (forced JSON schema), handoffs (`HandoffTool` + `HandoffRegistry`), usage tracking, `run_agents_concurrently`. |
| `conversation.rs` | `structs/conversation.py` | Shared transcript: add / record assistant tool turns / attach tool results / `Tool Executor` rows / search / compact / clear / delete-last; `messages_for` (typed shared context: own rows → assistant, others → `"{speaker}: {content}"` user turns); `to_llm_turns` (incl. tool rows); `history_string` with dynamic context window; **all 14 `OutputType` variants** (`list`, `dict`, `str`/`all`, `final`, `json`, `yaml`→JSON, `dict-all-except-first`, `list-final`, `str-all-except-first`, `dict-final`); JSON export/import. |
| `llm.rs` | `utils/litellm_wrapper.py` | `SwarmLlm` trait (`complete` + streaming with callback), `LlmRequest`/`LlmResponse`/`LlmToolCall`, `request_json` (forced tool-call structured output with parse-fallback and a self-repair retry), `extract_json` (fences + balanced-brace), `ScriptedLlm` for tests, and `ModelRouterLlm` (feature `router`) bridging to Phoenix's `ModelRouter` incl. true token streaming. |
| `tools.rs` | `swarms/tools/` | `SwarmTool` trait, `ToolRegistry` (register closures/tools, dedup schemas, `execute` with retry budget), `function_schema` (OpenAI shape), `DeferredCatalog` implementing `dynamic_tools` + `tool_search` (keyword scoring, load-on-search). |
| `memory.rs` | long-term memory / RAG | `SwarmsMemory` trait, `StoreMemory` (SurrealDB-backed, keyword-scored retrieval), `render_memory_context` RAG preamble. |
| `transforms.rs` | `structs/transforms.py` | `TransformConfig` + middle-out compression (preserve system head + N recent, drop/truncate center). |
| `channels.rs` | `*_channel.py` | `CommsChannel` trait: `FileChannel` (`## @name` markdown), `QueueChannel` (notify-based wait), `HttpChannel` (feature `http`), **`SurrealChannel`** (durable board on SurrealDB — an improvement over the Python SQLite/Redis channels). |
| `store/` | persistence | `SwarmsStore` trait (agents, conversations, runs, run events, artifacts, long-term memory) with **`MemorySwarmsStore`** and **`SurrealSwarmsStore`** (embedded `mem://`, remote `ws://`, or Phoenix's shared DB via `from_shared_database`, schema-version guard, `UPSERT type::thing` idioms identical to `phoenix-swarm`). |
| `types.rs` | shared | `OutputType`, `SwarmType` (36 variants, lenient parsing), `AgentSpec`, `SwarmRouterConfig`, `UsageSnapshot`, `estimate_tokens`. |
| `api.rs` (feature `server`) | *improvement* | Operator HTTP API: register/list/delete agents, run agent, **run any swarm type with fallbacks**, auto-swarm, runs + events, conversations, memory add/search. Mount via `router(state)` or `plugin_router(state)` (`/api/plugins/phoenix.swarms/v1`). |

## 2. Structures (`structures/`)

Router-dispatchable (Python `SwarmRouter` 14, in `swarm_router.rs` with `build_structure`
factory, up-front validation, and **ordered fallback swarms — first to complete wins**):

1. `AgentRearrange` — flow DSL `"a -> b, c -> d"` (parallel steps inside a step), team
   awareness preamble, `explain()`, loop-over-steps. (`agent_rearrange.rs`)
2. `SequentialWorkflow` — flow built from roster, collab preamble, **drift-detection judge**
   with threshold + rerun budget. (`sequential.rs`)
3. `ConcurrentWorkflow` — same task to all agents, per-agent error capture (`store`/`raise`). (`concurrent.rs`)
4. `GroupChat` — bid-based speaker selection (score 0-1 JSON bids, threshold, recency
   penalty/window, lull termination). (`groupchat.rs`)
5. `MultiAgentRouter` — boss structured handoffs → selected specialists run concurrently,
   `skip_null_tasks`. (`multi_agent_router.rs`)
6. `HierarchicalSwarm` — director emits `OrderBatch` (structured), workers execute
   (parallel or sequential), **reassignment recovery loop** with `[RECOVERY]` markers,
   director feedback and `JudgeReport` scoring options, loop continuation prompt. (`hierarchical.rs`)
7. `MajorityVoting` — concurrent voters + consensus agent (5-part rubric). (`majority_voting.rs`)
8. `MixtureOfAgents` — layerwise workers, prev-layer synthesis feed, aggregator. (`mixture_of_agents.rs`)
9. `CouncilAsAJudge` — one judge per dimension (accuracy/helpfulness/clarity/depth/actionability) + aggregator. (`council.rs`)
10. `HeavySwarm` — decomposer generates role questions (`generate_specialized_questions`),
    default/medium/heavy variants (4/3/15 specialists), per-worker timeout, synthesis leader
    with decision-grade report prompt. (`heavy_swarm.rs`)
11. `LLMCouncil` — independent answers → letter-anonymization → peer ranking → chairman synthesis. (`council.rs`)
12. `DebateWithJudge` — pro/con/judge rounds, verdict becomes next topic. (`council.rs`)
13. `RoundRobin` — deterministic `agents[t % N]` schedule with turn headers. (`round_robin.rs`)
14. `PlannerWorkerSwarm` — priority/dependency task queue with optimistic versioning,
    bounded worker pool, `CycleVerdict` judge with gaps/follow-ups/fresh-start. (`planner_worker.rs`)

Standalone (factory-reachable and directly constructible):

- `GraphWorkflow` — nodes/edges, Kahn layers, cycle rejection, predecessor-output prompts,
  multi-loop iteration seeding, parallel layers with `max_parallel_nodes`. (`graph_workflow.rs`)
- `PhasedFanOutWorkflow` — lead emits `WorkflowPlan` (phases/steps, `{step_id}`/`{item}`
  placeholders, `for_each` fan-out, per-step `output_schema`), validation + repair loop,
  bounded phase concurrency, lead combines `return_steps`. (`phased_fan_out.rs`)
- `PlannerGeneratorEvaluator` — planner (thresholds) → generator → evaluator with
  deterministic threshold enforcement, feedback loop, `HarnessResult`. (`planner_generator_evaluator.rs`)
- `AutoSwarmBuilder` — LLM designs a `SwarmRouterConfig` (BOSS rubric, name dedup) and
  returns the spec or executes it via `SwarmRouter::from_config`. (`auto_swarm_builder.rs`)
- `BatchedGridWorkflow` (agent[i]↔task[i] grid), `SelfMoaSeq` (N samples + sliding-window
  aggregation), `AdvisorSwarm` (advisor guides, executor acts), `AuctionSwarm`
  (confidence/cost bids, top-k), `Broadcast` / `OneToOne` / `OneToThree`, `ForestSwarm`
  (tree routing), `ModelRouter` (pick-then-execute), `AgentRouter` (keyword/embedding
  best-agent), `SpreadSheetSwarm` (RFC-4180 CSV export with the swarms column contract),
  and the social algorithms `circular/star/grid/mesh/pyramid_swarm`. (`misc_structures.rs`)
- Reasoning agents: `ReasoningDuo`, `SelfConsistencyAgent`, `TreeOfThoughts`
  (propose/evaluate value search), `ReflexionAgent` (act→evaluate→reflect→refine with
  bounded memory), `GkpAgent` (generated knowledge prompting). (`reasoning.rs`)
- `AgentRegistry` (thread-safe, queries, JSON snapshot) and `AgentLoader`
  (markdown frontmatter / JSON / CSV). (`agent_registry.rs`, `agent_loader.rs`)
- `CronJob` — interval strings (`30s`/`5m`/`1h`/`2d`), background handle with
  consecutive-error budget and callback hook. (`cron_job.rs`)

## 3. Persistence & runs

Every structure records a durable run (`begin_run` → events (`run_started`,
`agent_completed`, `flow_completed`, judge verdicts, …) → `finish_run`) in SurrealDB
tables `agent`, `conversation`, `run`, `run_event`, `artifact`, `memory` (or in memory
when no store is wired). This is a deliberate improvement over Python's file-based
autosave: run history, event logs, conversations, and memory are queryable through the
store trait and the HTTP API.

## 4. Usage

```rust
use phoenix_swarms::{SwarmContext, SwarmAgent, SwarmRouter, SwarmRouterSettings, SwarmType, OutputType};
use std::sync::Arc;

// Production LLM: ModelRouterLlm::new(build_router(&config, None, None))
// Tests/CI:      ScriptedLlm::from_texts(vec![...])
let ctx = SwarmContext::new(llm); // .with_store(Arc::new(SurrealSwarmsStore::connect_memory("phoenix").await?))

let agents = vec![
    Arc::new(SwarmAgent::builder("researcher", ctx.llm.clone()).description("gathers facts").build()),
    Arc::new(SwarmAgent::builder("writer", ctx.llm.clone()).description("writes prose").build()),
];

let router = SwarmRouter::new(
    ctx, "pipeline", "research then write",
    SwarmType::SequentialWorkflow, agents,
    SwarmRouterSettings::new().max_loops(1).output_type(OutputType::Str),
    vec![SwarmType::ConcurrentWorkflow], // fallback chain
)?;
let output = router.run("draft the announcement").await?;
```

HTTP (feature `server`):

```rust
let app = phoenix_swarms::plugin_router(phoenix_swarms::SwarmsApiState::new(ctx));
// POST /api/plugins/phoenix.swarms/v1/swarms/run
// {"swarm_type":"hierarchical_swarm","agents":["director","w1","w2"],"task":"...","max_loops":2}
```

## 5. Deviations from Python (all documented in-code)

- `OutputType::Yaml` renders JSON (no serde_yaml dependency).
- Message-role naming keeps Python semantics (`System`, `Tool Executor`, speaker-name rows).
- HeavySwarm/LLMCouncil default model names are passed through verbatim; the actual
  provider resolution happens in Phoenix's `ModelRouter`.
- Token counting is the chars/4 estimate (matching swarms' approximation), used only for
  context-window bookkeeping.
- Embedding-based routing (`AgentRouter`) accepts an injectable embedding function;
  keyword overlap is the default scorer.
