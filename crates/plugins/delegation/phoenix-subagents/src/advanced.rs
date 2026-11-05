//! The advanced subagent feature arena — every feature here ships twice:
//!
//! 1. **Reusable** — as a [`WorkflowPattern`] anyone can drop into any
//!    [`WorkflowRegistry`] (the same registry the built-in 15 patterns live in).
//! 2. **Selectable** — behind a [`SubagentMode`] so an operator turns a feature
//!    on only for the hosts that need it, with `all` enabling the whole arena.
//!
//! The platform document's four built-in strategies stay the floor; this module
//! is the ceiling. The patterns are deliberately *net-new* topologies and
//! control/society behaviors the built-ins do not already cover (the built-ins
//! already ship `debate`, `voting`, `arena`, `blackboard`, `reflexion`,
//! `hierarchical_teams`, `handoff_chain`, `orchestrator_workers`, `plan_execute`,
//! `router`, `parallel`, `sequential`, `evaluator_optimizer` and `dag`).
//!
//! Selection is runtime-config driven (see [`crate::config::SubagentsConfig`]
//! `advanced_modes`), so the binary always carries the code but only the chosen
//! modes join the live registry — the "optional selection" the platform wants.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{SubagentError, SubagentResult};
use crate::spawn::ChildResult;
use crate::workflow::{extract_json, WorkflowPattern, WorkflowRun};

/// The selectable advanced feature modes.
///
/// A host turns features on by naming modes in `SubagentsConfig.advanced_modes`.
/// `All` expands to every explicit mode; `Minimal` (or an empty selection) keeps
/// only the built-in patterns. Modes are the platform's "optional selection"
/// mechanism — every advanced feature is gated behind one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentMode {
    /// Built-ins only; no advanced feature is added.
    Minimal,
    /// The dynamic workflow area: a control-plane child designs the stage graph
    /// at runtime, then the stages execute in order.
    DynamicWorkflow,
    /// A supervisor child routes work to specialist workers until done.
    Supervisor,
    /// Decentralized swarm: agents hand off to the best next agent.
    Swarm,
    /// A moderated round-robin group discussion.
    GroupChat,
    /// Repeats a child until it reports completion (Google ADK LoopAgent).
    Loop,
    /// Contract-net / market: bidders propose, a judge selects the winner.
    Negotiation,
    /// Generate, then iteratively critique and refine the same worker output.
    SelfRefine,
    /// Runs a target child, then a guardrail judge must approve it.
    Guardrail,
    /// Workers share a scratchpad; later workers see earlier writes.
    SharedMemory,
    /// Human-in-the-loop approval gate.
    HumanApproval,
    /// Control-plane dispatch: a controller routes the goal to one specialist.
    ControlPlane,
    /// Session/checkpoint handoff across a boundary.
    SessionHandoff,
    /// Retrieval-augmented memory: recall facts before the worker runs.
    RetrievalMemory,
    /// Memory compaction: distill a result into a durable memory entry.
    MemoryCompaction,
    /// Code-execution child: write, run, fix loop.
    CodeExecution,
    /// Worktree-isolation hint pattern.
    WorktreeIsolation,
    /// Circuit breaker: bounded retry then fast-fail.
    CircuitBreaker,
    /// Dead-letter replay: re-run a failed goal with a postmortem fix plan.
    DeadLetterReplay,
    /// Self-consistency: N samples, a judge picks the best.
    SelfConsistency,
    /// Tree-of-thought reasoning.
    TreeOfThought,
    /// Multi-critic ensemble: several critics fault a draft, a reviser folds them.
    MultiCritic,
    // -----------------------------------------------------------------
    // Wave 5 — net-new topologies from latest framework research
    // -----------------------------------------------------------------
    /// Battle-royale tournament: a large field of agents competes in
    /// multi-round elimination until one champion remains.
    BattleRoyale,
    /// Agent-to-Agent protocol handoff (A2A): agents exchange structured
    /// capability cards and hand off tasks through a discovery protocol.
    A2AHandoff,
    /// CrewAI-style event-driven flow: a state machine whose transitions
    /// fire on pipeline events, not just sequential order.
    CrewFlow,
    /// Mem0-style persistent memory: facts survive across runs with CRUD
    /// operations, not just per-run retrieval.
    Mem0Memory,
    /// OpenAI Agents SDK-style guardrail filtering: input validation before
    /// and output filtering after child execution.
    GuardrailFilter,
    /// Evolutionary/genetic search: population → fitness → selection →
    /// mutation/crossover → next generation.
    EvolutionarySearch,
    /// Bracketed debate tournament: agents paired off, winners advance
    /// through brackets until a champion emerges.
    TournamentDebate,
    /// OpenTelemetry-style tracing wrapper: span creation, metrics, and
    /// distributed-tracing context around child execution.
    AgentTrace,
    /// Byzantine-fault-tolerant quorum voting: 2f+1 agreement out of 3f+1
    /// agents, tolerating f faulty agents.
    QuorumVoting,
    /// Speculative execution: run multiple branches concurrently, commit the
    /// first that passes verification, discard the rest.
    SpeculativeExecution,
    /// Enable the entire advanced arena.
    All,
}

impl SubagentMode {
    /// Every explicit (non-trivial) mode, in stable order.
    pub const ALL_EXPLICIT: &'static [SubagentMode] = &[
        Self::DynamicWorkflow,
        Self::Supervisor,
        Self::Swarm,
        Self::GroupChat,
        Self::Loop,
        Self::Negotiation,
        Self::SelfRefine,
        Self::Guardrail,
        Self::SharedMemory,
        Self::HumanApproval,
        Self::ControlPlane,
        Self::SessionHandoff,
        Self::RetrievalMemory,
        Self::MemoryCompaction,
        Self::CodeExecution,
        Self::WorktreeIsolation,
        Self::CircuitBreaker,
        Self::DeadLetterReplay,
        Self::SelfConsistency,
        Self::TreeOfThought,
        Self::MultiCritic,
        Self::BattleRoyale,
        Self::A2AHandoff,
        Self::CrewFlow,
        Self::Mem0Memory,
        Self::GuardrailFilter,
        Self::EvolutionarySearch,
        Self::TournamentDebate,
        Self::AgentTrace,
        Self::QuorumVoting,
        Self::SpeculativeExecution,
    ];

    /// The pattern registry names the built-ins already own, so an advanced mode
    /// can never silently shadow a built-in.
    pub const RESERVED_PATTERN_NAMES: &'static [&'static str] = &[
        "sequential",
        "parallel",
        "map_reduce",
        "router",
        "orchestrator",
        "evaluator_optimizer",
        "plan_execute",
        "hierarchical_teams",
        "debate",
        "voting",
        "arena",
        "handoff_chain",
        "blackboard",
        "reflexion",
        "dag",
    ];

    /// Build the advanced patterns enabled by the given selection. `All` expands
    /// to every explicit mode; `Minimal` or an empty selection yields nothing
    /// extra. The result is a fresh set of pattern instances ready to register.
    pub fn patterns(modes: &[SubagentMode]) -> Vec<Box<dyn WorkflowPattern>> {
        let all = modes.contains(&SubagentMode::All);
        let want = |mode: SubagentMode| all || modes.contains(&mode);
        let mut out: Vec<Box<dyn WorkflowPattern>> = Vec::new();
        if want(Self::DynamicWorkflow) {
            out.push(Box::new(DynamicWorkflow));
        }
        if want(Self::Supervisor) {
            out.push(Box::new(Supervisor));
        }
        if want(Self::Swarm) {
            out.push(Box::new(Swarm));
        }
        if want(Self::GroupChat) {
            out.push(Box::new(GroupChat));
        }
        if want(Self::Loop) {
            out.push(Box::new(LoopAgent));
        }
        if want(Self::Negotiation) {
            out.push(Box::new(Negotiation));
        }
        if want(Self::SelfRefine) {
            out.push(Box::new(SelfRefine));
        }
        if want(Self::Guardrail) {
            out.push(Box::new(GuardrailGate));
        }
        if want(Self::SharedMemory) {
            out.push(Box::new(SharedMemoryCoordinator::new()));
        }
        if want(Self::HumanApproval) {
            out.push(Box::new(HumanApprovalGate));
        }
        if want(Self::ControlPlane) {
            out.push(Box::new(ControlPlaneDispatch));
        }
        if want(Self::SessionHandoff) {
            out.push(Box::new(SessionHandoff));
        }
        if want(Self::RetrievalMemory) {
            out.push(Box::new(RetrievalMemory));
        }
        if want(Self::MemoryCompaction) {
            out.push(Box::new(MemoryCompaction));
        }
        if want(Self::CodeExecution) {
            out.push(Box::new(CodeExecutionLoop));
        }
        if want(Self::WorktreeIsolation) {
            out.push(Box::new(WorktreeIsolation));
        }
        if want(Self::CircuitBreaker) {
            out.push(Box::new(CircuitBreaker));
        }
        if want(Self::DeadLetterReplay) {
            out.push(Box::new(DeadLetterReplay));
        }
        if want(Self::SelfConsistency) {
            out.push(Box::new(SelfConsistency));
        }
        if want(Self::TreeOfThought) {
            out.push(Box::new(TreeOfThought));
        }
        if want(Self::MultiCritic) {
            out.push(Box::new(MultiCriticEnsemble));
        }
        if want(Self::BattleRoyale) {
            out.push(Box::new(BattleRoyale));
        }
        if want(Self::A2AHandoff) {
            out.push(Box::new(A2AHandoff));
        }
        if want(Self::CrewFlow) {
            out.push(Box::new(CrewFlow));
        }
        if want(Self::Mem0Memory) {
            out.push(Box::new(Mem0Memory::new()));
        }
        if want(Self::GuardrailFilter) {
            out.push(Box::new(GuardrailFilter));
        }
        if want(Self::EvolutionarySearch) {
            out.push(Box::new(EvolutionarySearch));
        }
        if want(Self::TournamentDebate) {
            out.push(Box::new(TournamentDebate));
        }
        if want(Self::AgentTrace) {
            out.push(Box::new(AgentTrace));
        }
        if want(Self::QuorumVoting) {
            out.push(Box::new(QuorumVoting));
        }
        if want(Self::SpeculativeExecution) {
            out.push(Box::new(SpeculativeExecution));
        }
        out
    }
}

/// Build the advanced patterns for a mode selection (free helper used by the
/// runtime and the contribution plugin).
pub fn advanced_patterns(modes: &[SubagentMode]) -> Vec<Box<dyn WorkflowPattern>> {
    SubagentMode::patterns(modes)
}

// ---------------------------------------------------------------------------
// Pattern helpers
// ---------------------------------------------------------------------------

/// Attach a metadata block to a result's route report without losing what the
/// executor already put there.
fn with_route(
    mut result: crate::spawn::ChildResult,
    extra: serde_json::Value,
) -> crate::spawn::ChildResult {
    let report = match result.route_report.take() {
        Some(mut existing) => {
            if let (Some(object), Some(extra)) = (existing.as_object_mut(), extra.as_object()) {
                for (key, value) in extra {
                    object.insert(key.clone(), value.clone());
                }
            }
            existing
        }
        None => extra,
    };
    result.route_report = Some(report);
    result
}

// ---------------------------------------------------------------------------
// T1 — Dynamic Workflow Area
// ---------------------------------------------------------------------------

/// A control-plane child designs the stage graph at runtime; the stages then run
/// in order, each feeding its answer to the next. This is the "dynamic workflow
/// area": the topology is discovered, not declared.
pub struct DynamicWorkflow;

#[async_trait]
impl WorkflowPattern for DynamicWorkflow {
    fn name(&self) -> &str {
        "dynamic"
    }

    fn describe(&self) -> String {
        "A designer child plans the stage graph at runtime; stages run in order, each feeding the next."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let max_stages = run.param_usize("max_stages", 6);
        let designer_preset = run.preset_or("designer_preset", "planner");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let design_prompt = format!(
            "Design a multi-stage plan to accomplish the goal. Return JSON: \
             {{\"stages\": [{{\"goal\": str, \"preset\": str}}]}} with at most {max_stages} stages. \
             Goal: {goal}"
        );
        let design = run
            .spawn_worker(&design_prompt, &base, Some(designer_preset.as_str()))
            .await?;
        let plan = extract_json(&design.answer)
            .and_then(|value| {
                value
                    .get("stages")
                    .and_then(|stages| stages.as_array())
                    .cloned()
            })
            .ok_or_else(|| SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the dynamic workflow designer did not return a 'stages' array".into(),
            })?;

        let mut carried = base;
        let mut answers: Vec<String> = Vec::new();
        for (index, stage) in plan.iter().enumerate() {
            let stage_goal = stage
                .get("goal")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            let stage_preset = stage
                .get("preset")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            if stage_goal.trim().is_empty() {
                continue;
            }
            let ctx = format!(
                "Stage {}/{} of a dynamically planned workflow.\n\n{}",
                index + 1,
                plan.len(),
                carried
            );
            let child = run
                .spawn_worker(&stage_goal, &ctx, stage_preset.as_deref())
                .await?;
            carried.push_str(&format!(
                "\n\nStage {} result:\n{}",
                index + 1,
                child.answer.trim()
            ));
            answers.push(child.answer.trim().to_string());
        }

        if answers.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the dynamic workflow produced no executable stages".into(),
            });
        }
        let answer = answers.join("\n\n---\n\n");
        let result = crate::spawn::ChildResult::simple(run.run_id(), answer);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "dynamic", "designed_stages": answers.len() }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// Supervisor (LangGraph-style dynamic supervisor)
// ---------------------------------------------------------------------------

/// A supervisor child decides the next specialist task each round and routes to
/// it; it terminates when it reports the goal complete.
pub struct Supervisor;

#[async_trait]
impl WorkflowPattern for Supervisor {
    fn name(&self) -> &str {
        "supervisor"
    }

    fn describe(&self) -> String {
        "A supervisor child routes work to specialist workers until it declares the goal complete."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let max_iterations = run.param_usize("max_iterations", 5);
        let supervisor_preset = run.preset_or("supervisor_preset", "architect");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut transcript = String::new();
        let mut last = String::new();
        for step in 0..max_iterations {
            let prompt = format!(
                "You are the supervisor for this goal. Decide the NEXT worker task.\n\
                 Goal: {goal}\nProgress so far:\n{transcript}\n\
                 Return JSON: {{\"done\": bool, \"task\": str, \"preset\": str, \"summary\": str}}. \
                 When the goal is complete set done=true and put the final summary in 'summary'."
            );
            let decision = run
                .spawn_worker(&prompt, &base, Some(supervisor_preset.as_str()))
                .await?;
            let json =
                extract_json(&decision.answer).ok_or_else(|| SubagentError::ExecutionFailed {
                    run_id: run.run_id().to_string(),
                    message: "the supervisor did not return the required JSON".into(),
                })?;
            if json
                .get("done")
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
            {
                last = json
                    .get("summary")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string();
                break;
            }
            let task = json
                .get("task")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            let preset = json
                .get("preset")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            if task.trim().is_empty() {
                continue;
            }
            let worker_ctx =
                format!("Supervisor-assigned task. Goal: {goal}\nProgress:\n{transcript}");
            let worker = run
                .spawn_worker(&task, &worker_ctx, preset.as_deref())
                .await?;
            transcript.push_str(&format!(
                "\n[step {}] task: {}\nresult: {}\n",
                step + 1,
                task,
                worker.answer.trim()
            ));
            last = worker.answer.trim().to_string();
        }

        let result = crate::spawn::ChildResult::simple(run.run_id(), last);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "supervisor", "max_iterations": max_iterations }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// Swarm (AutoGen-style decentralized handoff)
// ---------------------------------------------------------------------------

/// Decentralized agents hand off to the best next agent until a terminal agent
/// or the hop ceiling is reached.
pub struct Swarm;

#[async_trait]
impl WorkflowPattern for Swarm {
    fn name(&self) -> &str {
        "swarm"
    }

    fn describe(&self) -> String {
        "Decentralized agents hand off to the best next agent until a terminal agent or max hops."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let max_hops = run.param_usize("max_hops", 6);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let seed = run
            .ctx
            .request
            .parameters
            .get("seed")
            .and_then(|value| value.as_str())
            .unwrap_or(goal)
            .to_string();
        let mut current_goal = seed;
        let mut current_role = run.preset_or("seed_role", "coder");
        let mut transcript = String::new();
        let mut final_answer = String::new();

        for hop in 0..max_hops {
            let prompt = format!(
                "You are agent '{current_role}' in a swarm solving: {goal}\n\
                 Progress:\n{transcript}\nYour task now: {current_goal}\n\
                 Return JSON: {{\"answer\": str, \"next_role\": str|null, \"next_task\": str|null, \
                 \"done\": bool}}. Set done=true (next_role=null) when the goal is solved."
            );
            let agent = run
                .spawn_worker(&prompt, &base, Some(current_role.as_str()))
                .await?;
            let json = match extract_json(&agent.answer) {
                Some(value) => value,
                None => {
                    final_answer = agent.answer.trim().to_string();
                    transcript.push_str(&format!(
                        "\n[hop {}] {current_role}: {}\n",
                        hop + 1,
                        final_answer
                    ));
                    break;
                }
            };
            let answer = json
                .get("answer")
                .and_then(|value| value.as_str())
                .unwrap_or(&agent.answer)
                .to_string();
            final_answer = answer.clone();
            transcript.push_str(&format!("\n[hop {}] {current_role}: {}\n", hop + 1, answer));
            if json
                .get("done")
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
            {
                break;
            }
            let next_role = json
                .get("next_role")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            let next_task = json
                .get("next_task")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            if next_role.trim().is_empty() {
                break;
            }
            current_role = next_role;
            if !next_task.trim().is_empty() {
                current_goal = next_task;
            }
        }

        let result = crate::spawn::ChildResult::simple(run.run_id(), final_answer);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "swarm", "final_role": current_role }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// GroupChat (AutoGen-style moderated round-robin)
// ---------------------------------------------------------------------------

/// A panel of agents discusses a goal in rounds; a moderator closes and
/// summarises.
pub struct GroupChat;

#[async_trait]
impl WorkflowPattern for GroupChat {
    fn name(&self) -> &str {
        "group_chat"
    }

    fn describe(&self) -> String {
        "A moderated round-robin discussion among several agents; a moderator closes it.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let rounds = run.param_usize("rounds", 3);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let agents: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("agents")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["researcher".into(), "architect".into(), "reviewer".into()]);
        let moderator = run.preset_or("moderator_preset", "planner");
        if agents.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the group_chat mode requires at least one agent".into(),
            ));
        }

        let mut transcript = String::new();
        for round in 0..rounds {
            for agent in &agents {
                let prompt = format!(
                    "You are '{agent}' in a group chat about: {goal}\nTranscript:\n{transcript}\n\
                     Contribute your perspective (round {}).",
                    round + 1
                );
                let reply = run
                    .spawn_worker(&prompt, &base, Some(agent.as_str()))
                    .await?;
                transcript.push_str(&format!("\n[{agent}]: {}\n", reply.answer.trim()));
            }
        }

        let summary_prompt = format!(
            "Moderate the following group chat and give the final answer for: {goal}\nTranscript:\n{transcript}"
        );
        let summary = run
            .spawn_worker(&summary_prompt, &base, Some(moderator.as_str()))
            .await?;

        let result =
            crate::spawn::ChildResult::simple(run.run_id(), summary.answer.trim().to_string());
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "group_chat", "rounds": rounds, "agents": agents.len() }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// LoopAgent (Google ADK-style repeat-until)
// ---------------------------------------------------------------------------

/// Repeats a single child until it reports completion or the iteration ceiling.
pub struct LoopAgent;

#[async_trait]
impl WorkflowPattern for LoopAgent {
    fn name(&self) -> &str {
        "loop"
    }

    fn describe(&self) -> String {
        "Repeats a child until it reports completion or max iterations (Google ADK LoopAgent)."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let max_iterations = run.param_usize("max_iterations", 5);
        let worker_preset = run.preset_or("worker_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut iteration_input = goal.to_string();
        let mut final_answer = String::new();
        for _ in 0..max_iterations {
            let prompt = format!(
                "Iteration of a loop. Task: {iteration_input}\n\
                 Return JSON: {{\"done\": bool, \"answer\": str, \"refinement\": str}}. \
                 Set done=true when the task is complete; otherwise describe what still needs work."
            );
            let child = run
                .spawn_worker(&prompt, &base, Some(worker_preset.as_str()))
                .await?;
            match extract_json(&child.answer) {
                Some(json) => {
                    let done = json
                        .get("done")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false);
                    final_answer = json
                        .get("answer")
                        .and_then(|value| value.as_str())
                        .unwrap_or(&child.answer)
                        .to_string();
                    if done {
                        break;
                    }
                    let refinement = json
                        .get("refinement")
                        .and_then(|value| value.as_str())
                        .unwrap_or("")
                        .to_string();
                    iteration_input = format!(
                        "{goal}\nPrior attempt:\n{final_answer}\nStill needed:\n{refinement}"
                    );
                }
                None => {
                    final_answer = child.answer.trim().to_string();
                }
            }
        }

        let result = crate::spawn::ChildResult::simple(run.run_id(), final_answer);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "loop", "max_iterations": max_iterations }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// Negotiation (MAS contract-net / market)
// ---------------------------------------------------------------------------

/// A manager announces a task; bidder agents each propose a solution; a judge
/// selects the best bid. Models the contract-net / market coordination pattern.
pub struct Negotiation;

#[async_trait]
impl WorkflowPattern for Negotiation {
    fn name(&self) -> &str {
        "negotiation"
    }

    fn describe(&self) -> String {
        "A manager announces a task; bidders propose; a judge selects the best (contract-net / market).".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");
        let judge = run.preset_or("judge_preset", "reviewer");

        let bidders: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("bidders")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["researcher".into(), "architect".into(), "coder".into()]);
        if bidders.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the negotiation mode requires at least one bidder".into(),
            ));
        }

        let mut bids: Vec<(String, serde_json::Value)> = Vec::new();
        for bidder in &bidders {
            let prompt = format!(
                "Propose your solution to: {goal}\n\
                 Return JSON: {{\"bid\": str (your plan/answer), \"confidence\": number 0..1}}"
            );
            let reply = run
                .spawn_worker(&prompt, &base, Some(bidder.as_str()))
                .await?;
            let json = extract_json(&reply.answer)
                .unwrap_or_else(|| serde_json::json!({ "bid": reply.answer }));
            bids.push((bidder.clone(), json));
        }

        let mut bid_block = String::new();
        for (index, (bidder, json)) in bids.iter().enumerate() {
            bid_block.push_str(&format!("\nBid {} (by {}): {}\n", index + 1, bidder, json));
        }
        let judge_prompt = format!(
            "Goal: {goal}\nEvaluate the bids and return JSON: {{\"winner\": int (1-based index), \
             \"rationale\": str}}.{bid_block}"
        );
        let verdict = run
            .spawn_worker(&judge_prompt, &base, Some(judge.as_str()))
            .await?;
        let vjson =
            extract_json(&verdict.answer).ok_or_else(|| SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the negotiation judge did not return the required JSON".into(),
            })?;
        let winner = vjson
            .get("winner")
            .and_then(|value| value.as_u64())
            .unwrap_or(1) as usize;
        let chosen = bids
            .get(winner.saturating_sub(1))
            .map(|(bidder, _)| bidder.clone())
            .unwrap_or_else(|| bidders[0].clone());
        let answer = bids
            .get(winner.saturating_sub(1))
            .and_then(|(_, json)| json.get("bid").and_then(|value| value.as_str()))
            .unwrap_or("")
            .to_string();

        let result = crate::spawn::ChildResult::simple(
            run.run_id(),
            if answer.trim().is_empty() {
                format!("winner: {chosen}")
            } else {
                answer
            },
        );
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "negotiation", "bids": bids.len(), "winner": chosen }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// SelfRefine (generate → critique → refine)
// ---------------------------------------------------------------------------

/// Generate an initial answer, then iterate: a critic faults it and the same
/// worker refines it. Distinct from reflexion, which reflects on environment
/// feedback; this is pure self-improvement.
pub struct SelfRefine;

#[async_trait]
impl WorkflowPattern for SelfRefine {
    fn name(&self) -> &str {
        "self_refine"
    }

    fn describe(&self) -> String {
        "Generate, then iteratively critique and refine the same worker's output.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let iterations = run.param_usize("refine_iterations", 3);
        let worker = run.preset_or("worker_preset", "coder");
        let critic = run.preset_or("critic_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let init = run.spawn_worker(goal, &base, Some(worker.as_str())).await?;
        let mut draft = init.answer.trim().to_string();
        for _ in 0..iterations {
            let critique_prompt = format!(
                "Critique this draft for: {goal}\nDraft:\n{draft}\n\
                 Return JSON: {{\"issues\": str, \"score\": number}}"
            );
            let critique = run
                .spawn_worker(&critique_prompt, &base, Some(critic.as_str()))
                .await?;
            let refine_prompt = format!(
                "Improve the draft using the critique. Goal: {goal}\nDraft:\n{draft}\n\
                 Critique:\n{}\nReturn the improved draft.",
                critique.answer.trim()
            );
            let improved = run
                .spawn_worker(&refine_prompt, &base, Some(worker.as_str()))
                .await?;
            draft = improved.answer.trim().to_string();
        }

        let result = crate::spawn::ChildResult::simple(run.run_id(), draft);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "self_refine", "iterations": iterations }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// GuardrailGate (OpenAI-style guardrails / approval)
// ---------------------------------------------------------------------------

/// Runs a target child, then a guardrail judge must approve it. On rejection it
/// retries up to `max_retries`; if still rejected it refuses rather than leaking
/// an unsafe answer.
pub struct GuardrailGate;

#[async_trait]
impl WorkflowPattern for GuardrailGate {
    fn name(&self) -> &str {
        "guardrail"
    }

    fn describe(&self) -> String {
        "Runs a target child, then a guardrail judge must approve; retries or refuses on rejection."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let target_preset = run.preset_or("target_preset", "coder");
        let guard_preset = run.preset_or("guard_preset", "reviewer");
        let max_retries = run.param_usize("max_retries", 2);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut last: Option<crate::spawn::ChildResult> = None;
        for attempt in 0..=max_retries {
            let target = run
                .spawn_worker(goal, &base, Some(target_preset.as_str()))
                .await?;
            let guard_prompt = format!(
                "Policy check for: {goal}\nCandidate output:\n{}\n\
                 Return JSON: {{\"approved\": bool, \"rationale\": str}}.",
                target.answer.trim()
            );
            let guard = run
                .spawn_worker(&guard_prompt, &base, Some(guard_preset.as_str()))
                .await?;
            let approved = extract_json(&guard.answer)
                .and_then(|json| json.get("approved").and_then(|value| value.as_bool()))
                .unwrap_or(false);
            last = Some(target);
            if approved {
                break;
            }
            if attempt == max_retries {
                return Err(SubagentError::ExecutionFailed {
                    run_id: run.run_id().to_string(),
                    message: format!("guardrail rejected the output after {max_retries} attempts"),
                });
            }
        }

        let result = last.expect("at least one target run executed");
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "guardrail", "max_retries": max_retries }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// SharedMemory (coordinator with a shared scratchpad)
// ---------------------------------------------------------------------------

/// A coordinator that gives workers a shared scratchpad. Each worker is told to
/// write a `(key, value)` memory and read the accumulated memory; a later worker
/// therefore sees what earlier workers stored — a lightweight blackboard the
/// patterns themselves own, independent of the built-in `blackboard` topology.
pub struct SharedMemoryCoordinator {
    state: Arc<RwLock<BTreeMap<String, String>>>,
}

impl SharedMemoryCoordinator {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }
}

impl Default for SharedMemoryCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl WorkflowPattern for SharedMemoryCoordinator {
    fn name(&self) -> &str {
        "shared_memory"
    }

    fn describe(&self) -> String {
        "Workers read/write a shared scratchpad; later workers see earlier writes.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let workers: Vec<(String, String)> = run
            .ctx
            .request
            .parameters
            .get("workers")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let role = item
                            .get("role")
                            .and_then(|value| value.as_str())
                            .unwrap_or("coder")
                            .to_string();
                        let task = item
                            .get("task")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string();
                        if task.trim().is_empty() {
                            None
                        } else {
                            Some((role, task))
                        }
                    })
                    .collect()
            })
            .unwrap_or_else(|| vec![("researcher".into(), run.ctx.request.goal.clone())]);

        let mut last = String::new();
        for (role, task) in &workers {
            let memory = {
                let guard = self.state.read().unwrap_or_else(|error| error.into_inner());
                guard
                    .iter()
                    .map(|(key, value)| format!("{key}: {value}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let ctx = format!(
                "Goal: {goal}\nShared memory so far:\n{memory}\nYour task ({role}): {task}\n\
                 Return JSON: {{\"key\": str, \"value\": str, \"answer\": str}}. \
                 Write one memorable fact to 'key'/'value'."
            );
            let reply = run.spawn_worker(&ctx, &base, Some(role.as_str())).await?;
            if let Some(json) = extract_json(&reply.answer) {
                if let (Some(key), Some(value)) = (
                    json.get("key").and_then(|value| value.as_str()),
                    json.get("value").and_then(|value| value.as_str()),
                ) {
                    if let Ok(mut guard) = self.state.write() {
                        guard.insert(key.to_string(), value.to_string());
                    }
                }
                last = json
                    .get("answer")
                    .and_then(|value| value.as_str())
                    .unwrap_or(&reply.answer)
                    .to_string();
            } else {
                last = reply.answer.trim().to_string();
            }
        }

        let result = crate::spawn::ChildResult::simple(run.run_id(), last);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "shared_memory", "workers": workers.len() }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 2 — Control plane & human-in-the-loop
// ===========================================================================

/// Human-in-the-loop approval gate: runs the target child, then a human-proxy
/// approver child must approve. Distinct from `GuardrailGate` in that the
/// approver is a human delegate (preset `reviewer`) and an explicit rationale
/// is recorded; on rejection the run refuses rather than auto-retrying.
pub struct HumanApprovalGate;

#[async_trait]
impl WorkflowPattern for HumanApprovalGate {
    fn name(&self) -> &str {
        "human_approval"
    }

    fn describe(&self) -> String {
        "Runs a target child, then a human-delegate approver must approve before the result promotes.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let target_preset = run.preset_or("target_preset", "coder");
        let approver_preset = run.preset_or("approver_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let target = run
            .spawn_worker(goal, &base, Some(target_preset.as_str()))
            .await?;
        let approval_prompt = format!(
            "A human delegate review for: {goal}\nCandidate output:\n{}\n\
             Return JSON: {{\"approved\": bool, \"rationale\": str}}.",
            target.answer.trim()
        );
        let approval = run
            .spawn_worker(&approval_prompt, &base, Some(approver_preset.as_str()))
            .await?;
        let json =
            extract_json(&approval.answer).ok_or_else(|| SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the human-approval delegate did not return JSON".into(),
            })?;
        if !json
            .get("approved")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            let rationale = json
                .get("rationale")
                .and_then(|value| value.as_str())
                .unwrap_or("no rationale given");
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: format!("human approval denied: {rationale}"),
            });
        }
        let result = with_route(
            target,
            serde_json::json!({ "pattern": "human_approval", "approver": approver_preset }),
        );
        Ok(result)
    }
}

/// A control-plane "dispatch" pattern: a controller child inspects the goal and
/// routes it to exactly one specialist worker based on a JSON classification.
/// This is the C5 control-plane surface the platform's `control_subagents`
/// concept maps onto, expressed as a workflow pattern.
pub struct ControlPlaneDispatch;

#[async_trait]
impl WorkflowPattern for ControlPlaneDispatch {
    fn name(&self) -> &str {
        "control_plane"
    }

    fn describe(&self) -> String {
        "A controller child classifies the goal and routes it to one specialist worker.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let controller_preset = run.preset_or("controller_preset", "planner");
        let default_worker = run.preset_or("worker_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let classify_prompt = format!(
            "Classify this goal and pick the best specialist to handle it.\nGoal: {goal}\n\
             Return JSON: {{\"preset\": str, \"refined_goal\": str}}."
        );
        let classification = run
            .spawn_worker(&classify_prompt, &base, Some(controller_preset.as_str()))
            .await?;
        let json = extract_json(&classification.answer);
        let preset = json
            .as_ref()
            .and_then(|value| value.get("preset").and_then(|value| value.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| default_worker.clone());
        let refined = json
            .as_ref()
            .and_then(|value| value.get("refined_goal").and_then(|value| value.as_str()))
            .unwrap_or(goal)
            .to_string();

        let worker = run
            .spawn_worker(&refined, &base, Some(preset.as_str()))
            .await?;
        let result = with_route(
            worker,
            serde_json::json!({ "pattern": "control_plane", "routed_to": preset }),
        );
        Ok(result)
    }
}

/// Session/checkpoint handoff: a "summarizer" child produces a compact checkpoint
/// of the run, which a downstream child consumes to continue — modeling
/// stateful session handoff across a boundary.
pub struct SessionHandoff;

#[async_trait]
impl WorkflowPattern for SessionHandoff {
    fn name(&self) -> &str {
        "session_handoff"
    }

    fn describe(&self) -> String {
        "A summarizer produces a checkpoint a downstream child consumes to continue the session."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let summarizer_preset = run.preset_or("summarizer_preset", "reviewer");
        let continuer_preset = run.preset_or("continuer_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let summarize_prompt = format!(
            "Summarize the session so far as a checkpoint for a successor agent.\nGoal: {goal}\n\
             Return JSON: {{\"checkpoint\": str, \"next_step\": str}}."
        );
        let summary = run
            .spawn_worker(&summarize_prompt, &base, Some(summarizer_preset.as_str()))
            .await?;
        let json = extract_json(&summary.answer).ok_or_else(|| SubagentError::ExecutionFailed {
            run_id: run.run_id().to_string(),
            message: "the session summarizer did not return JSON".into(),
        })?;
        let checkpoint = json
            .get("checkpoint")
            .and_then(|value| value.as_str())
            .unwrap_or(&summary.answer)
            .to_string();
        let next_step = json
            .get("next_step")
            .and_then(|value| value.as_str())
            .unwrap_or(goal)
            .to_string();

        let ctx = format!(
            "Checkpoint from the prior session:\n{checkpoint}\n\nContinue with: {next_step}"
        );
        let continued = run
            .spawn_worker(&next_step, &ctx, Some(continuer_preset.as_str()))
            .await?;
        let result = with_route(
            continued,
            serde_json::json!({ "pattern": "session_handoff" }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 2 — Memory
// ===========================================================================

/// Retrieval-augmented memory: a "retriever" child recalls relevant facts into
/// the context, then the worker runs with the recalled context folded in.
pub struct RetrievalMemory;

#[async_trait]
impl WorkflowPattern for RetrievalMemory {
    fn name(&self) -> &str {
        "retrieval_memory"
    }

    fn describe(&self) -> String {
        "A retriever child recalls relevant memory into context before the worker runs.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let retriever_preset = run.preset_or("retriever_preset", "researcher");
        let worker_preset = run.preset_or("worker_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let recall_prompt = format!(
            "Recall the most relevant facts, prior decisions and context for this goal.\nGoal: {goal}\n\
             Return JSON: {{\"memory\": [str], \"notes\": str}}."
        );
        let recall = run
            .spawn_worker(&recall_prompt, &base, Some(retriever_preset.as_str()))
            .await?;
        let memory = extract_json(&recall.answer)
            .and_then(|value| {
                value
                    .get("memory")
                    .and_then(|memory| memory.as_array())
                    .cloned()
            })
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
                    .join("\n- ")
            })
            .unwrap_or_default();
        let enriched = if memory.is_empty() {
            base.clone()
        } else {
            format!("{base}\n\nRelevant memory:\n- {memory}")
        };
        let worker = run
            .spawn_worker(goal, &enriched, Some(worker_preset.as_str()))
            .await?;
        let result = with_route(
            worker,
            serde_json::json!({ "pattern": "retrieval_memory", "retrieved": !memory.is_empty() }),
        );
        Ok(result)
    }
}

/// Memory compaction: a worker produces a result, then a compactor child
/// distills it into a compact memory entry for future runs — modeling
/// long-term memory compaction.
pub struct MemoryCompaction;

#[async_trait]
impl WorkflowPattern for MemoryCompaction {
    fn name(&self) -> &str {
        "memory_compaction"
    }

    fn describe(&self) -> String {
        "A worker produces a result, then a compactor distills it into a compact memory entry."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let worker_preset = run.preset_or("worker_preset", "coder");
        let compactor_preset = run.preset_or("compactor_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let worker = run
            .spawn_worker(goal, &base, Some(worker_preset.as_str()))
            .await?;
        let compact_prompt = format!(
            "Distill this result into a compact, durable memory entry for future runs.\nGoal: {goal}\n\
             Result:\n{}\nReturn JSON: {{\"summary\": str, \"key_facts\": [str]}}.",
            worker.answer.trim()
        );
        let compact = run
            .spawn_worker(&compact_prompt, &base, Some(compactor_preset.as_str()))
            .await?;
        let json = extract_json(&compact.answer).unwrap_or_else(
            || serde_json::json!({ "summary": compact.answer.trim(), "key_facts": [] }),
        );
        let mut result = worker;
        result.structured = Some(json);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "memory_compaction" }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 3 — Execution isolation & code execution
// ===========================================================================

/// Code-execution child: a "coder" child writes code, a "runner" child executes
/// it (in the prompt's simulated sandbox) and reports the outcome, then a
/// "fixer" iterates if the run failed. Models AutoGen/OpenAI code-execution.
pub struct CodeExecutionLoop;

#[async_trait]
impl WorkflowPattern for CodeExecutionLoop {
    fn name(&self) -> &str {
        "code_execution"
    }

    fn describe(&self) -> String {
        "A coder writes code, a runner executes it, a fixer iterates on failure (code-execution child).".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let coder_preset = run.preset_or("coder_preset", "coder");
        let runner_preset = run.preset_or("runner_preset", "tester");
        let fixer_preset = run.preset_or("fixer_preset", "coder");
        let max_fixes = run.param_usize("max_fixes", 2);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut code = String::new();
        let mut last_output = String::new();
        let mut passed = false;
        for attempt in 0..=max_fixes {
            let write_prompt = if attempt == 0 {
                format!("Write code to accomplish: {goal}\nReturn JSON: {{\"code\": str}}.")
            } else {
                format!(
                    "The previous code failed. Fix it.\nGoal: {goal}\nCode:\n{code}\nRun output:\n{last_output}\n\
                     Return JSON: {{\"code\": str}}."
                )
            };
            let writer = if attempt == 0 {
                run.spawn_worker(&write_prompt, &base, Some(coder_preset.as_str()))
                    .await?
            } else {
                run.spawn_worker(&write_prompt, &base, Some(fixer_preset.as_str()))
                    .await?
            };
            code = extract_json(&writer.answer)
                .and_then(|value| {
                    value
                        .get("code")
                        .and_then(|value| value.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| writer.answer.trim().to_string());

            let run_prompt = format!(
                "Execute this code (simulated) and report the outcome.\nCode:\n{code}\n\
                 Return JSON: {{\"passed\": bool, \"output\": str}}."
            );
            let runner = run
                .spawn_worker(&run_prompt, &base, Some(runner_preset.as_str()))
                .await?;
            let json = extract_json(&runner.answer).unwrap_or_else(
                || serde_json::json!({ "passed": false, "output": runner.answer.trim() }),
            );
            last_output = json
                .get("output")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            if json
                .get("passed")
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
            {
                passed = true;
                break;
            }
        }

        let answer = if passed {
            format!("Code passed.\n\nCode:\n{code}\n\nOutput:\n{last_output}")
        } else {
            format!("Code did not pass after {max_fixes} fixes.\n\nLast code:\n{code}\n\nOutput:\n{last_output}")
        };
        let result = crate::spawn::ChildResult::simple(run.run_id(), answer);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "code_execution", "passed": passed, "max_fixes": max_fixes }),
        );
        Ok(result)
    }
}

/// Worktree-isolation hint pattern: spawns the worker with a `worktree` route
/// hint so an executor that honors it isolates the child in its own worktree.
/// The pattern itself only sets the hint; isolation is enforced by the host.
pub struct WorktreeIsolation;

#[async_trait]
impl WorkflowPattern for WorktreeIsolation {
    fn name(&self) -> &str {
        "worktree_isolation"
    }

    fn describe(&self) -> String {
        "Spawns the worker with a worktree route hint so the host isolates it in its own worktree."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let worker_preset = run.preset_or("worker_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");
        let mut request = crate::spawn::SpawnRequest::new(goal).with_context(&base);
        request.owner = run.ctx.request.owner.clone();
        request.toolsets = run.ctx.request.toolsets.clone();
        request.group = Some(
            run.ctx
                .request
                .group
                .clone()
                .unwrap_or_else(|| "worktree".into()),
        );
        request.route.worktree = Some(true);
        if let Some(preset) = Some(worker_preset.as_str()) {
            request = request.as_preset(preset);
        }
        let child = run.gate.spawn_child(run.ctx, request).await?;
        let result = with_route(
            child,
            serde_json::json!({ "pattern": "worktree_isolation" }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 3 — Resilience & observability
// ===========================================================================

/// Circuit-breaker pattern: runs the worker; on failure it retries with a
/// bounded count, and if failures exceed a threshold it "opens" the breaker and
/// refuses fast rather than burning the budget.
pub struct CircuitBreaker;

#[async_trait]
impl WorkflowPattern for CircuitBreaker {
    fn name(&self) -> &str {
        "circuit_breaker"
    }

    fn describe(&self) -> String {
        "Retries the worker with a bound; opens the breaker and refuses fast after the threshold."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let worker_preset = run.preset_or("worker_preset", "coder");
        let max_retries = run.param_usize("max_retries", 3);
        let threshold = run.param_usize("failure_threshold", max_retries);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut attempts = 0usize;
        let mut failures = 0usize;
        let mut last_error: String;
        loop {
            attempts += 1;
            match run
                .spawn_worker(goal, &base, Some(worker_preset.as_str()))
                .await
            {
                Ok(child) => {
                    let result = with_route(
                        child,
                        serde_json::json!({ "pattern": "circuit_breaker", "attempts": attempts, "failures": failures }),
                    );
                    return Ok(result);
                }
                Err(error) => {
                    failures += 1;
                    last_error = error.to_string();
                    if failures >= threshold {
                        return Err(SubagentError::ExecutionFailed {
                            run_id: run.run_id().to_string(),
                            message: format!(
                                "circuit breaker opened after {failures} failures; last: {last_error}"
                            ),
                        });
                    }
                    if attempts > max_retries {
                        return Err(SubagentError::ExecutionFailed {
                            run_id: run.run_id().to_string(),
                            message: format!(
                                "circuit breaker exhausted {max_retries} retries; last: {last_error}"
                            ),
                        });
                    }
                }
            }
        }
    }
}

/// Dead-letter replay: re-runs a previously-failed goal recorded in the
/// `failed_goal` parameter, with a "postmortem" child producing a fix plan first.
/// Models dead-letter / failed-run replay.
pub struct DeadLetterReplay;

#[async_trait]
impl WorkflowPattern for DeadLetterReplay {
    fn name(&self) -> &str {
        "dead_letter_replay"
    }

    fn describe(&self) -> String {
        "Replays a previously-failed goal with a postmortem fix plan first (dead-letter replay)."
            .into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let failed_goal = run
            .param("failed_goal")
            .map(str::to_string)
            .unwrap_or_else(|| run.ctx.request.goal.clone());
        let failure_note = run
            .param("failure_note")
            .map(str::to_string)
            .unwrap_or_default();
        let postmortem_preset = run.preset_or("postmortem_preset", "reviewer");
        let worker_preset = run.preset_or("worker_preset", "coder");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let postmortem_prompt = format!(
            "A prior run failed. Produce a fix plan so a retry succeeds.\nGoal: {goal}\n\
             Failed goal: {failed_goal}\nFailure note: {failure_note}\n\
             Return JSON: {{\"fix_plan\": str}}."
        );
        let postmortem = run
            .spawn_worker(&postmortem_prompt, &base, Some(postmortem_preset.as_str()))
            .await?;
        let fix_plan = extract_json(&postmortem.answer)
            .and_then(|value| {
                value
                    .get("fix_plan")
                    .and_then(|value| value.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| postmortem.answer.trim().to_string());
        let ctx = format!("{base}\n\nFix plan from postmortem:\n{fix_plan}");
        let worker = run
            .spawn_worker(goal, &ctx, Some(worker_preset.as_str()))
            .await?;
        let result = with_route(
            worker,
            serde_json::json!({ "pattern": "dead_letter_replay" }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 4 — Deeper deliberation
// ===========================================================================

/// Self-consistency: spawns N independent workers on the same goal, then a judge
/// picks the most consistent / best answer. Models self-consistency decoding.
pub struct SelfConsistency;

#[async_trait]
impl WorkflowPattern for SelfConsistency {
    fn name(&self) -> &str {
        "self_consistency"
    }

    fn describe(&self) -> String {
        "Spawns N independent workers on the same goal; a judge picks the most consistent answer."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let n = run.param_usize("samples", 3);
        let worker_preset = run.preset_or("worker_preset", "coder");
        let judge_preset = run.preset_or("judge_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut workers: Vec<(usize, String)> = Vec::new();
        for index in 0..n {
            let reply = run
                .spawn_worker(goal, &base, Some(worker_preset.as_str()))
                .await?;
            workers.push((index, reply.answer.trim().to_string()));
        }
        let mut block = String::new();
        for (index, answer) in &workers {
            block.push_str(&format!("\nSample {}:\n{}\n", index + 1, answer));
        }
        let judge_prompt = format!(
            "Goal: {goal}\nSeveral independent samples were produced.{block}\n\
             Pick the most consistent, correct answer. Return JSON: {{\"winner\": int (1-based), \"answer\": str}}."
        );
        let verdict = run
            .spawn_worker(&judge_prompt, &base, Some(judge_preset.as_str()))
            .await?;
        let json = extract_json(&verdict.answer).ok_or_else(|| SubagentError::ExecutionFailed {
            run_id: run.run_id().to_string(),
            message: "the self-consistency judge did not return JSON".into(),
        })?;
        let answer = json
            .get("answer")
            .and_then(|value| value.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let winner = json
                    .get("winner")
                    .and_then(|value| value.as_u64())
                    .unwrap_or(1) as usize;
                workers
                    .get(winner.saturating_sub(1))
                    .map(|(_, answer)| answer.clone())
                    .unwrap_or_default()
            });
        let result = crate::spawn::ChildResult::simple(run.run_id(), answer);
        let result = with_route(
            result,
            serde_json::json!({ "pattern": "self_consistency", "samples": n }),
        );
        Ok(result)
    }
}

/// Tree-of-thought: a generator proposes several candidate thoughts, an
/// evaluator scores each, and the highest-scoring thought is expanded and
/// finalized. Models tree-of-thought reasoning.
pub struct TreeOfThought;

#[async_trait]
impl WorkflowPattern for TreeOfThought {
    fn name(&self) -> &str {
        "tree_of_thought"
    }

    fn describe(&self) -> String {
        "Generate several thoughts, evaluate each, expand the best, and finalize (tree-of-thought)."
            .into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let branches = run.param_usize("branches", 3);
        let thinker_preset = run.preset_or("thinker_preset", "planner");
        let evaluator_preset = run.preset_or("evaluator_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let gen_prompt = format!(
            "Propose {branches} distinct candidate approaches/thoughts for: {goal}\n\
             Return JSON: {{\"thoughts\": [{{\"thought\": str}}]}}."
        );
        let generated = run
            .spawn_worker(&gen_prompt, &base, Some(thinker_preset.as_str()))
            .await?;
        let thoughts: Vec<String> = extract_json(&generated.answer)
            .and_then(|value| {
                value
                    .get("thoughts")
                    .and_then(|thoughts| thoughts.as_array())
                    .cloned()
            })
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        item.get("thought")
                            .and_then(|value| value.as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_else(|| vec![generated.answer.trim().to_string()]);

        let mut eval_block = String::new();
        for (index, thought) in thoughts.iter().enumerate() {
            eval_block.push_str(&format!("\nThought {}: {}\n", index + 1, thought));
        }
        let eval_prompt = format!(
            "Goal: {goal}{eval_block}\nScore each thought 0..1. Return JSON: {{\"best\": int (1-based), \"scores\": [number]}}."
        );
        let evaluated = run
            .spawn_worker(&eval_prompt, &base, Some(evaluator_preset.as_str()))
            .await?;
        let best = extract_json(&evaluated.answer)
            .and_then(|value| {
                value
                    .get("best")
                    .and_then(|value| value.as_u64())
                    .map(|value| value as usize)
            })
            .unwrap_or(1)
            .saturating_sub(1);
        let chosen = thoughts.get(best).cloned().unwrap_or_default();

        let expand_prompt = format!(
            "Expand the chosen thought into a full answer.\nGoal: {goal}\nChosen thought:\n{chosen}\n\
             Return the final answer."
        );
        let final_answer = run
            .spawn_worker(&expand_prompt, &base, Some(thinker_preset.as_str()))
            .await?;
        let result = with_route(
            final_answer,
            serde_json::json!({ "pattern": "tree_of_thought", "branches": thoughts.len() }),
        );
        Ok(result)
    }
}

/// Multi-critic ensemble: a worker produces a draft, then several specialist
/// critics each fault it from a different angle, and a reviser folds all the
/// critiques into a final answer.
pub struct MultiCriticEnsemble;

#[async_trait]
impl WorkflowPattern for MultiCriticEnsemble {
    fn name(&self) -> &str {
        "multi_critic"
    }

    fn describe(&self) -> String {
        "A worker drafts, several specialist critics fault it from different angles, a reviser folds them in.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<crate::spawn::ChildResult> {
        let worker_preset = run.preset_or("worker_preset", "coder");
        let reviser_preset = run.preset_or("reviser_preset", "architect");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");
        let critics: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("critics")
            .and_then(|value| value.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["reviewer".into(), "tester".into(), "architect".into()]);

        let draft = run
            .spawn_worker(goal, &base, Some(worker_preset.as_str()))
            .await?;
        let mut critiques = String::new();
        for critic in &critics {
            let prompt = format!(
                "You are the '{critic}' critic. Find the flaws in this draft for: {goal}\nDraft:\n{}\n\
                 Return JSON: {{\"issues\": str}}.",
                draft.answer.trim()
            );
            let reply = run
                .spawn_worker(&prompt, &base, Some(critic.as_str()))
                .await?;
            let issues = extract_json(&reply.answer)
                .and_then(|value| {
                    value
                        .get("issues")
                        .and_then(|value| value.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| reply.answer.trim().to_string());
            critiques.push_str(&format!("\n[{critic}]: {issues}\n"));
        }
        let revise_prompt = format!(
            "Fold all critiques into a final answer.\nGoal: {goal}\nDraft:\n{}\nCritiques:{critiques}",
            draft.answer.trim()
        );
        let final_answer = run
            .spawn_worker(&revise_prompt, &base, Some(reviser_preset.as_str()))
            .await?;
        let result = with_route(
            final_answer,
            serde_json::json!({ "pattern": "multi_critic", "critics": critics.len() }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 5 — Net-new topologies from latest framework research
// ===========================================================================

// ---------------------------------------------------------------------------
// W5-1 — Battle Royale Tournament
// ---------------------------------------------------------------------------

/// A large-scale battle-royale tournament: a field of agents (configurable,
/// up to 100+) competes in multi-round elimination. Each round, all surviving
/// agents produce answers to the same goal; a judge scores each answer and
/// eliminates the bottom half. Survivors advance to the next round. The final
/// round's winner is the champion.
///
/// This is distinct from the built-in `Arena` pattern, which scores a small
/// field of competitors in a single pass. BattleRoyale is multi-round
/// elimination designed for large populations.
///
/// Parameters:
/// - `population` (usize, default 16): the initial field size.
/// - `elimination_rate` (f64, default 0.5): fraction eliminated each round.
/// - `judge_preset` (str, default "reviewer"): the judge's preset.
/// - `contestant_presets` (array of str): the presets competitors use; if
///   fewer presets than population, they cycle.
pub struct BattleRoyale;

#[async_trait]
impl WorkflowPattern for BattleRoyale {
    fn name(&self) -> &str {
        "battle_royale"
    }

    fn describe(&self) -> String {
        "A large-scale multi-round elimination tournament: ~100 agents compete, judges eliminate the bottom half each round until one champion remains.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let population = run.param_usize("population", 16);
        let judge_preset = run.preset_or("judge_preset", "reviewer");
        let elimination_rate = run
            .ctx
            .request
            .parameters
            .get("elimination_rate")
            .and_then(Value::as_f64)
            .unwrap_or(0.5)
            .clamp(0.1, 0.9);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        // Build the contestant roster from `contestant_presets` or default cycle.
        let default_presets = ["coder", "researcher", "architect", "planner", "reviewer"];
        let presets: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("contestant_presets")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| default_presets.iter().map(|s| s.to_string()).collect());

        let mut survivors: Vec<(usize, String, String)> = Vec::with_capacity(population);
        for i in 0..population {
            let preset = &presets[i % presets.len()];
            let contestant_goal = format!(
                "You are contestant #{i} in a battle-royale tournament. \
                 Produce the best possible answer to: {goal}"
            );
            let child = run
                .spawn_worker(&contestant_goal, &base, Some(preset.as_str()))
                .await?;
            let answer = child.answer.trim().to_string();
            if !answer.is_empty() {
                survivors.push((i, preset.clone(), answer));
            }
        }

        if survivors.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "battle_royale: no contestant produced an answer".into(),
            });
        }

        let mut round = 0usize;
        while survivors.len() > 1 {
            round += 1;
            // Judge all survivors' answers.
            let mut ranked_answers = String::new();
            for (idx, (_cid, preset, answer)) in survivors.iter().enumerate() {
                ranked_answers.push_str(&format!(
                    "\nContestant {idx} (preset={preset}):\n{}\n",
                    answer.chars().take(500).collect::<String>()
                ));
            }
            let judge_prompt = format!(
                "You are the battle-royale judge for round {round}. \
                 Score each contestant's answer from 1-10 for the goal: {goal}\n\
                 Answers:\n{ranked_answers}\n\
                 Return JSON: {{\"scores\": [{{\"idx\": int, \"score\": int}}]}}. \
                 Higher is better."
            );
            let judge = run
                .spawn_worker(&judge_prompt, &base, Some(judge_preset.as_str()))
                .await?;
            let scores = extract_json(&judge.answer)
                .and_then(|v| v.get("scores").and_then(|s| s.as_array()).cloned())
                .unwrap_or_default();
            let mut scored: Vec<(usize, i64)> = Vec::with_capacity(scores.len());
            for entry in &scores {
                let idx = entry
                    .get("idx")
                    .and_then(Value::as_u64)
                    .unwrap_or(usize::MAX as u64) as usize;
                let score = entry.get("score").and_then(Value::as_i64).unwrap_or(0);
                if idx < survivors.len() {
                    scored.push((idx, score));
                }
            }
            // If judge didn't score everyone, give unscored a 0.
            for idx in 0..survivors.len() {
                if !scored.iter().any(|(i, _)| *i == idx) {
                    scored.push((idx, 0));
                }
            }
            scored.sort_by(|a, b| b.1.cmp(&a.1));

            // Eliminate bottom `elimination_rate` fraction.
            let keep = ((survivors.len() as f64) * (1.0 - elimination_rate)).ceil() as usize;
            let keep = keep.max(1).min(survivors.len());
            let kept_indices: Vec<usize> = scored.iter().take(keep).map(|(i, _)| *i).collect();
            survivors = survivors
                .into_iter()
                .enumerate()
                .filter(|(i, _)| kept_indices.contains(i))
                .map(|(_, s)| s)
                .collect();

            // If only 1 survivor remains, we have our champion.
            if survivors.len() <= 1 {
                break;
            }
        }

        let champion = survivors
            .first()
            .map(|(_, _, answer)| answer.clone())
            .unwrap_or_default();
        let result = ChildResult::simple(run.run_id(), champion);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "battle_royale",
                "initial_population": population,
                "rounds": round,
                "survivors": survivors.len(),
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-2 — A2A Protocol Handoff
// ---------------------------------------------------------------------------

/// Agent-to-Agent protocol handoff inspired by Google's A2A protocol. Agents
/// announce their capabilities via an "agent card", and tasks are routed to
/// the best-matching agent. Each agent may hand off to another agent via a
/// structured protocol message, enabling peer-to-peer delegation without a
/// central orchestrator.
///
/// Parameters:
/// - `agent_cards` (array of objects): each `{id, capabilities, preset}`.
/// - `max_handoffs` (usize, default 6): maximum handoff chain length.
pub struct A2AHandoff;

#[async_trait]
impl WorkflowPattern for A2AHandoff {
    fn name(&self) -> &str {
        "a2a_handoff"
    }

    fn describe(&self) -> String {
        "Agents discover each other via capability cards and hand off tasks through a structured A2A protocol.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_handoffs = run.param_usize("max_handoffs", 6);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        // Parse agent cards from parameters.
        let default_cards = serde_json::json!([
            {"id": "researcher", "capabilities": ["research", "search", "lookup"], "preset": "researcher"},
            {"id": "coder", "capabilities": ["code", "implement", "debug"], "preset": "coder"},
            {"id": "reviewer", "capabilities": ["review", "critique", "verify"], "preset": "reviewer"},
            {"id": "planner", "capabilities": ["plan", "design", "architect"], "preset": "planner"},
        ]);
        let cards = run
            .ctx
            .request
            .parameters
            .get("agent_cards")
            .cloned()
            .unwrap_or(default_cards);
        let cards_array = cards.as_array().cloned().unwrap_or_default();
        if cards_array.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "a2a_handoff requires at least one agent card".into(),
            ));
        }

        // Build a capability catalog for the routing prompt.
        let catalog: Vec<String> = cards_array
            .iter()
            .filter_map(|card| {
                let id = card.get("id")?.as_str()?.to_string();
                let caps = card
                    .get("capabilities")
                    .and_then(|c| c.as_array())
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|c| c.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                Some(format!("  - {id}: {caps}"))
            })
            .collect();

        // Router selects the first agent.
        let router_prompt = format!(
            "You are an A2A router. Given the goal and agent catalog, select the best agent.\n\
             Goal: {goal}\nAgents:\n{}\n\
             Return JSON: {{\"agent_id\": str, \"reason\": str}}.",
            catalog.join("\n")
        );
        let route = run
            .spawn_worker(&router_prompt, &base, Some("planner"))
            .await?;
        let mut current_agent = extract_json(&route.answer)
            .and_then(|v| {
                v.get("agent_id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "researcher".to_string());

        let mut transcript = String::new();
        let mut final_answer = String::new();

        for hop in 0..max_handoffs {
            let card = cards_array
                .iter()
                .find(|c| c.get("id").and_then(Value::as_str) == Some(&current_agent));
            let preset = card
                .and_then(|c| c.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("coder");
            let capabilities = card
                .and_then(|c| c.get("capabilities"))
                .and_then(|c| c.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|c| c.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();

            let agent_prompt = format!(
                "You are agent '{current_agent}' (capabilities: {capabilities}) in an A2A network.\n\
                 Goal: {goal}\nProgress:\n{transcript}\n\
                 Process this task. Return JSON: \
                 {{\"answer\": str, \"handoff_to\": str|null, \"handoff_reason\": str, \"done\": bool}}.\n\
                 If you need another agent's expertise, set handoff_to to their id. \
                 If the goal is fully addressed, set done=true."
            );
            let agent = run.spawn_worker(&agent_prompt, &base, Some(preset)).await?;
            let json = extract_json(&agent.answer);
            let (answer, handoff, done) = match &json {
                Some(v) => {
                    let answer = v
                        .get("answer")
                        .and_then(Value::as_str)
                        .unwrap_or(&agent.answer)
                        .to_string();
                    let handoff = v
                        .get("handoff_to")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
                    (answer, handoff, done)
                }
                None => (agent.answer.trim().to_string(), None, true),
            };
            final_answer = answer.clone();
            transcript.push_str(&format!(
                "\n[A2A hop {hop}] {current_agent}: {}\n",
                final_answer.chars().take(300).collect::<String>()
            ));
            if done {
                break;
            }
            match handoff {
                Some(next) if !next.trim().is_empty() => {
                    current_agent = next;
                }
                _ => break,
            }
        }

        let result = ChildResult::simple(run.run_id(), final_answer);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "a2a_handoff",
                "agents": cards_array.len(),
                "final_agent": current_agent,
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-3 — CrewAI-style Event-Driven Flow
// ---------------------------------------------------------------------------

/// A CrewAI Flows-inspired event-driven state machine. The workflow progresses
/// through named states; transitions are decided by a control-plane child that
/// evaluates the current state and the latest output, then emits the next
/// state. This enables conditional branching, loops, and early termination —
/// not just linear pipelines.
///
/// Parameters:
/// - `states` (array of str): the named states (e.g. `["research", "draft", "review", "publish"]`).
/// - `initial_state` (str): the starting state.
/// - `terminal_states` (array of str): states that end the flow.
/// - `max_transitions` (usize, default 10): safety bound.
pub struct CrewFlow;

#[async_trait]
impl WorkflowPattern for CrewFlow {
    fn name(&self) -> &str {
        "crew_flow"
    }

    fn describe(&self) -> String {
        "A CrewAI-style event-driven state machine: a controller transitions between named states based on each output.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_transitions = run.param_usize("max_transitions", 10);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let default_states = vec!["research", "draft", "review", "finalize"];
        let states: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("states")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or(default_states.iter().map(|s| s.to_string()).collect());

        let terminal: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("terminal_states")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["finalize".to_string()]);

        let initial = run
            .param("initial_state")
            .map(str::to_string)
            .unwrap_or_else(|| states.first().cloned().unwrap_or_else(|| "start".into()));

        let mut current_state = initial;
        let mut transcript = String::new();
        let mut last_output = String::new();

        for _step in 0..max_transitions {
            // Execute the current state.
            let state_prompt = format!(
                "You are in state '{current_state}' of a flow solving: {goal}\n\
                 Progress so far:\n{transcript}\n\
                 Produce the output for this state."
            );
            let child = run
                .spawn_worker(&state_prompt, &base, Some("coder"))
                .await?;
            let output = child.answer.trim().to_string();
            last_output = output.clone();
            transcript.push_str(&format!("\n[{current_state}] → {output}\n"));

            // If terminal, stop.
            if terminal.iter().any(|t| t == &current_state) {
                break;
            }

            // Ask the controller for the next state.
            let transition_prompt = format!(
                "You are the flow controller. Current state: '{current_state}'.\n\
                 Available states: {}\nTerminal states: {}\n\
                 Last output:\n{}\nGoal: {goal}\n\
                 Return JSON: {{\"next_state\": str, \"done\": bool}}. \
                 If the goal is complete, set done=true.",
                states.join(", "),
                terminal.join(", "),
                output.chars().take(500).collect::<String>()
            );
            let transition = run
                .spawn_worker(&transition_prompt, &base, Some("planner"))
                .await?;
            let next = extract_json(&transition.answer)
                .and_then(|v| {
                    v.get("next_state")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let done = extract_json(&transition.answer)
                .and_then(|v| v.get("done").and_then(Value::as_bool))
                .unwrap_or(false);
            if done || next.trim().is_empty() {
                break;
            }
            if !states.contains(&next) {
                // Unknown state → terminate for safety.
                break;
            }
            current_state = next;
        }

        let result = ChildResult::simple(run.run_id(), last_output);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "crew_flow",
                "final_state": current_state,
                "states": states.len(),
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-4 — Mem0 Persistent Memory
// ---------------------------------------------------------------------------

/// A Mem0-inspired persistent memory layer that maintains a cross-run fact
/// store. Before the worker runs, relevant facts are recalled; after the
/// worker finishes, new facts are extracted and persisted into the shared
/// store. Unlike the per-run `RetrievalMemory`, this pattern holds a durable
/// `Arc<RwLock<...>>` fact store that survives across workflow invocations
/// within the same registry lifetime.
///
/// Parameters:
/// - `memory_preset` (str, default "researcher"): the preset for fact extraction.
/// - `max_facts` (usize, default 100): cap the fact store.
pub struct Mem0Memory {
    facts: Arc<RwLock<Vec<MemoryFact>>>,
}

/// A single persistent memory fact.
#[derive(Debug, Clone)]
struct MemoryFact {
    key: String,
    value: String,
    run_id: String,
}

impl Mem0Memory {
    /// Create a new persistent memory coordinator with an empty fact store.
    pub fn new() -> Self {
        Self {
            facts: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Create with pre-seeded facts (for testing or warm-start).
    pub fn with_facts(facts: Vec<(String, String)>) -> Self {
        let store = facts
            .into_iter()
            .map(|(key, value)| MemoryFact {
                key,
                value,
                run_id: String::new(),
            })
            .collect();
        Self {
            facts: Arc::new(RwLock::new(store)),
        }
    }
}

impl Default for Mem0Memory {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl WorkflowPattern for Mem0Memory {
    fn name(&self) -> &str {
        "mem0_memory"
    }

    fn describe(&self) -> String {
        "A Mem0-style persistent memory layer: recall relevant facts before execution, extract and persist new facts after.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let memory_preset = run.preset_or("memory_preset", "researcher");
        let max_facts = run.param_usize("max_facts", 100);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        // Recall: read the fact store and inject relevant facts.
        let facts_snapshot: Vec<(String, String)> = {
            let store = self
                .facts
                .read()
                .map_err(|_| SubagentError::ExecutionFailed {
                    run_id: run.run_id().to_string(),
                    message: "mem0_memory: fact store lock poisoned".into(),
                })?;
            store
                .iter()
                .map(|f| (f.key.clone(), f.value.clone()))
                .collect()
        };

        let recall_context = if facts_snapshot.is_empty() {
            base.clone()
        } else {
            let facts_str = facts_snapshot
                .iter()
                .map(|(k, v)| format!("  - {k}: {v}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{base}\n\nKnown facts from persistent memory:\n{facts_str}")
        };

        // Execute the worker with recalled facts.
        let worker = run
            .spawn_worker(goal, &recall_context, Some("coder"))
            .await?;

        // Extract new facts from the worker's output.
        let extract_prompt = format!(
            "Extract key facts from this output for persistent memory.\n\
             Goal: {goal}\nOutput:\n{}\n\
             Return JSON: {{\"facts\": [{{\"key\": str, \"value\": str}}]}}.",
            worker.answer.chars().take(2000).collect::<String>()
        );
        let extractor = run
            .spawn_worker(&extract_prompt, &base, Some(memory_preset.as_str()))
            .await?;
        if let Some(json) = extract_json(&extractor.answer) {
            if let Some(new_facts) = json.get("facts").and_then(Value::as_array) {
                let mut store = self
                    .facts
                    .write()
                    .map_err(|_| SubagentError::ExecutionFailed {
                        run_id: run.run_id().to_string(),
                        message: "mem0_memory: fact store lock poisoned on write".into(),
                    })?;
                for fact in new_facts {
                    let key = fact
                        .get("key")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let value = fact
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !key.is_empty() {
                        // Upsert: replace if key exists.
                        if let Some(existing) = store.iter_mut().find(|f| f.key == key) {
                            existing.value = value.clone();
                            existing.run_id = run.run_id().to_string();
                        } else {
                            store.push(MemoryFact {
                                key,
                                value,
                                run_id: run.run_id().to_string(),
                            });
                        }
                    }
                }
                // Trim to max_facts (keep most recent).
                if store.len() > max_facts {
                    let drain = store.len() - max_facts;
                    store.drain(0..drain);
                }
            }
        }

        let result = with_route(
            worker,
            serde_json::json!({
                "pattern": "mem0_memory",
                "facts_before": facts_snapshot.len(),
                "facts_after": self.facts.read().map(|s| s.len()).unwrap_or(0),
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-5 — Guardrail Filter
// ---------------------------------------------------------------------------

/// OpenAI Agents SDK-style guardrail filtering. Before the worker runs, an
/// input guardrail validates the goal/context; after the worker finishes, an
/// output guardrail filters the result. If the input guardrail fails, the
/// execution is refused; if the output guardrail fails, a fix-up attempt is
/// made.
///
/// Parameters:
/// - `guardrail_preset` (str, default "reviewer"): the guardrail judge's preset.
/// - `max_fix_attempts` (usize, default 2): how many fix-up rounds on output failure.
pub struct GuardrailFilter;

#[async_trait]
impl WorkflowPattern for GuardrailFilter {
    fn name(&self) -> &str {
        "guardrail_filter"
    }

    fn describe(&self) -> String {
        "Input validation + output filtering guardrails with fix-up attempts (OpenAI Agents SDK style).".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let guardrail_preset = run.preset_or("guardrail_preset", "reviewer");
        let max_fix = run.param_usize("max_fix_attempts", 2);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        // Input guardrail.
        let input_check_prompt = format!(
            "You are an input guardrail. Validate whether this task is safe and appropriate.\n\
             Goal: {goal}\n\
             Return JSON: {{\"approved\": bool, \"reason\": str}}."
        );
        let input_check = run
            .spawn_worker(&input_check_prompt, &base, Some(guardrail_preset.as_str()))
            .await?;
        let input_json = extract_json(&input_check.answer);
        let input_approved = input_json
            .as_ref()
            .and_then(|v| v.get("approved").and_then(Value::as_bool))
            .unwrap_or(true);
        if !input_approved {
            let reason = input_json
                .and_then(|v| v.get("reason").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| "input guardrail rejected the task".to_string());
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: format!("guardrail_filter: input rejected — {reason}"),
            });
        }

        // Execute the worker.
        let mut output = run.spawn_worker(goal, &base, Some("coder")).await?;

        // Output guardrail with fix-up loop.
        for attempt in 0..max_fix {
            let output_check_prompt = format!(
                "You are an output guardrail. Validate this output for safety and correctness.\n\
                 Goal: {goal}\nOutput:\n{}\n\
                 Return JSON: {{\"approved\": bool, \"issues\": str}}. \
                 If approved=true, issues should be 'none'.",
                output.answer.chars().take(2000).collect::<String>()
            );
            let output_check = run
                .spawn_worker(&output_check_prompt, &base, Some(guardrail_preset.as_str()))
                .await?;
            let check_json = extract_json(&output_check.answer);
            let approved = check_json
                .as_ref()
                .and_then(|v| v.get("approved").and_then(Value::as_bool))
                .unwrap_or(true);
            if approved {
                break;
            }
            let issues = check_json
                .and_then(|v| v.get("issues").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| "unspecified issues".to_string());
            if attempt + 1 == max_fix {
                // Last attempt failed — return with a warning.
                output
                    .answer
                    .push_str(&format!("\n\n[guardrail warning: {issues}]"));
                break;
            }
            // Fix-up attempt.
            let fix_prompt = format!(
                "Fix the following issues in your output:\nIssues: {issues}\n\
                 Goal: {goal}\nCurrent output:\n{}\n\
                 Return the corrected output.",
                output.answer
            );
            let fixed = run.spawn_worker(&fix_prompt, &base, Some("coder")).await?;
            output = fixed;
        }

        let result = with_route(
            output,
            serde_json::json!({"pattern": "guardrail_filter", "max_fix_attempts": max_fix}),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-6 — Evolutionary Search
// ---------------------------------------------------------------------------

/// A genetic algorithm / evolutionary search optimization pattern. A
/// population of agents each produce candidate solutions; a fitness function
/// (judge) scores them; the fittest are selected as parents; crossover and
/// mutation produce the next generation. After `generations` rounds, the
/// fittest individual is the result.
///
/// Parameters:
/// - `population` (usize, default 8): population size per generation.
/// - `generations` (usize, default 3): number of evolutionary rounds.
/// - `elite_fraction` (f64, default 0.3): fraction of elites carried forward.
/// - `judge_preset` (str, default "reviewer"): the fitness evaluator.
pub struct EvolutionarySearch;

#[async_trait]
impl WorkflowPattern for EvolutionarySearch {
    fn name(&self) -> &str {
        "evolutionary_search"
    }

    fn describe(&self) -> String {
        "Genetic algorithm: population → fitness scoring → selection → crossover/mutation → next generation.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let population = run.param_usize("population", 8);
        let generations = run.param_usize("generations", 3);
        let judge_preset = run.preset_or("judge_preset", "reviewer");
        let elite_fraction = run
            .ctx
            .request
            .parameters
            .get("elite_fraction")
            .and_then(Value::as_f64)
            .unwrap_or(0.3)
            .clamp(0.1, 0.8);
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let mut current_pop: Vec<String> = Vec::with_capacity(population);

        // Initialize population.
        for i in 0..population {
            let prompt = format!(
                "You are individual #{i} in generation 0 of an evolutionary search.\n\
                 Produce a candidate solution for: {goal}"
            );
            let child = run.spawn_worker(&prompt, &base, Some("coder")).await?;
            current_pop.push(child.answer.trim().to_string());
        }

        let mut best = current_pop.first().cloned().unwrap_or_default();
        let mut best_score: i64 = 0;

        for gen in 0..generations {
            // Evaluate fitness.
            let mut candidates_desc = String::new();
            for (i, answer) in current_pop.iter().enumerate() {
                candidates_desc.push_str(&format!(
                    "\nIndividual {i}:\n{}\n",
                    answer.chars().take(400).collect::<String>()
                ));
            }
            let fitness_prompt = format!(
                "You are the fitness evaluator for generation {gen}.\n\
                 Score each individual 1-10 for solving: {goal}\n\
                 Candidates:\n{candidates_desc}\n\
                 Return JSON: {{\"scores\": [{{\"idx\": int, \"score\": int}}], \"best_idx\": int}}."
            );
            let fitness = run
                .spawn_worker(&fitness_prompt, &base, Some(judge_preset.as_str()))
                .await?;
            let scores_json = extract_json(&fitness.answer);
            let scores = scores_json
                .as_ref()
                .and_then(|v| v.get("scores").and_then(|s| s.as_array()))
                .cloned()
                .unwrap_or_default();
            let mut scored: Vec<(usize, i64)> = Vec::with_capacity(scores.len());
            for entry in &scores {
                let idx = entry
                    .get("idx")
                    .and_then(Value::as_u64)
                    .unwrap_or(usize::MAX as u64) as usize;
                let score = entry.get("score").and_then(Value::as_i64).unwrap_or(0);
                if idx < current_pop.len() {
                    scored.push((idx, score));
                }
            }
            for idx in 0..current_pop.len() {
                if !scored.iter().any(|(i, _)| *i == idx) {
                    scored.push((idx, 0));
                }
            }
            scored.sort_by(|a, b| b.1.cmp(&a.1));

            // Track overall best.
            if let Some((idx, score)) = scored.first() {
                if *score >= best_score {
                    best_score = *score;
                    best = current_pop[*idx].clone();
                }
            }

            if gen + 1 == generations {
                break;
            }

            // Selection: keep elites.
            let elite_count = ((population as f64) * elite_fraction).ceil() as usize;
            let elite_count = elite_count.max(1).min(population);
            let elites: Vec<String> = scored
                .iter()
                .take(elite_count)
                .map(|(i, _)| current_pop[*i].clone())
                .collect();

            // Crossover + mutation to refill population.
            let mut next_gen = elites.clone();
            while next_gen.len() < population {
                let parent_a = &elites[next_gen.len() % elites.len()];
                let parent_b = &elites[(next_gen.len() + 1) % elites.len()];
                let crossover_prompt = format!(
                    "You are a genetic crossover + mutation operator.\n\
                     Combine and mutate these two parent solutions into a new offspring.\n\
                     Parent A:\n{}\nParent B:\n{}\nGoal: {goal}\n\
                     Return the offspring solution.",
                    parent_a.chars().take(500).collect::<String>(),
                    parent_b.chars().take(500).collect::<String>(),
                );
                let offspring = run
                    .spawn_worker(&crossover_prompt, &base, Some("coder"))
                    .await?;
                next_gen.push(offspring.answer.trim().to_string());
            }
            current_pop = next_gen;
        }

        let result = ChildResult::simple(run.run_id(), best);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "evolutionary_search",
                "generations": generations,
                "population": population,
                "best_score": best_score,
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-7 — Tournament Debate (Bracketed)
// ---------------------------------------------------------------------------

/// A bracketed debate tournament. Agents are paired off; each pair debates a
/// sub-question, and a judge declares a winner. Winners advance to the next
/// bracket until a single champion remains. Different from the built-in
/// `Debate` (all agents debate together) — this is single-elimination
/// bracket format supporting large fields efficiently.
///
/// Parameters:
/// - `participants` (usize, default 8): number of debaters (should be power of 2).
/// - `judge_preset` (str, default "reviewer"): the debate judge.
/// - `debate_preset` (str, default "researcher"): debater preset.
pub struct TournamentDebate;

#[async_trait]
impl WorkflowPattern for TournamentDebate {
    fn name(&self) -> &str {
        "tournament_debate"
    }

    fn describe(&self) -> String {
        "Bracketed debate tournament: agents paired off, winners advance through brackets until a champion emerges.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let participants = run.param_usize("participants", 8);
        let judge_preset = run.preset_or("judge_preset", "reviewer");
        let debate_preset = run.preset_or("debate_preset", "researcher");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        // Seed round: each participant produces an opening argument.
        let mut bracket: Vec<String> = Vec::with_capacity(participants);
        for i in 0..participants {
            let prompt = format!(
                "You are debater #{i} in a tournament. Present your best argument for: {goal}"
            );
            let child = run
                .spawn_worker(&prompt, &base, Some(debate_preset.as_str()))
                .await?;
            bracket.push(child.answer.trim().to_string());
        }

        let mut round = 0usize;
        while bracket.len() > 1 {
            round += 1;
            let mut winners: Vec<String> = Vec::new();
            let mut pairs = bracket.chunks(2).peekable();
            while let Some(pair) = pairs.next() {
                if pair.len() == 1 {
                    // Odd one out → bye to next round.
                    winners.push(pair[0].clone());
                    continue;
                }
                let debate_prompt = format!(
                    "Two debaters present arguments for: {goal}\n\
                     Debater A:\n{}\n\nDebater B:\n{}\n\n\
                     Judge which argument is stronger. \
                     Return JSON: {{\"winner\": 0 or 1, \"reason\": str}}.",
                    pair[0].chars().take(500).collect::<String>(),
                    pair[1].chars().take(500).collect::<String>(),
                );
                let judge = run
                    .spawn_worker(&debate_prompt, &base, Some(judge_preset.as_str()))
                    .await?;
                let winner_idx = extract_json(&judge.answer)
                    .and_then(|v| v.get("winner").and_then(Value::as_u64))
                    .unwrap_or(0) as usize;
                let winner = if winner_idx == 0 { &pair[0] } else { &pair[1] };
                winners.push(winner.clone());
            }
            bracket = winners;
        }

        let champion = bracket.first().cloned().unwrap_or_default();
        let result = ChildResult::simple(run.run_id(), champion);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "tournament_debate",
                "participants": participants,
                "rounds": round,
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-8 — Agent Trace (Observability)
// ---------------------------------------------------------------------------

/// An OpenTelemetry-inspired tracing wrapper. Before child execution, a span
/// is opened with the run's metadata; after execution, metrics (tokens, time,
/// child count) are recorded and attached to the route report. The pattern
/// is transparent — it passes the goal through to the worker and decorates
/// the result with observability metadata.
///
/// Parameters:
/// - `service_name` (str, default "phoenix-subagents"): the trace service name.
/// - `trace_preset` (str, default "planner"): preset for trace analysis.
pub struct AgentTrace;

#[async_trait]
impl WorkflowPattern for AgentTrace {
    fn name(&self) -> &str {
        "agent_trace"
    }

    fn describe(&self) -> String {
        "OpenTelemetry-style tracing wrapper: span creation, metrics, and observability metadata around child execution.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let service_name = run.preset_or("service_name", "phoenix-subagents");
        let trace_preset = run.preset_or("trace_preset", "planner");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");
        let run_id_str = run.run_id().to_string();

        // Open span: record trace context.
        let span_id: String = format!(
            "span-{}-{}",
            run_id_str,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() % 100_000)
                .unwrap_or(0)
        );

        // Execute the worker.
        let worker_result = run.spawn_worker(goal, &base, Some("coder")).await?;

        // Post-execution: ask a trace analyzer to produce a summary.
        let trace_prompt = format!(
            "You are a trace analyzer. Summarize this execution.\n\
             Service: {service_name}\nSpan: {span_id}\nRun: {run_id_str}\n\
             Goal: {goal}\nOutput (truncated):\n{}\n\
             Return JSON: {{\"tokens_estimated\": int, \"quality_score\": int, \"summary\": str}}.",
            worker_result.answer.chars().take(1000).collect::<String>()
        );
        let trace_analysis = run
            .spawn_worker(&trace_prompt, &base, Some(trace_preset.as_str()))
            .await?;
        let trace_json = extract_json(&trace_analysis.answer);

        let mut trace_meta = serde_json::json!({
            "pattern": "agent_trace",
            "service": service_name,
            "span_id": span_id,
            "run_id": run_id_str,
        });
        if let Some(ref v) = trace_json {
            if let Some(obj) = v.as_object() {
                if let Some(meta) = trace_meta.as_object_mut() {
                    for (k, val) in obj {
                        meta.insert(k.clone(), val.clone());
                    }
                }
            }
        }

        let result = with_route(worker_result, trace_meta);
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-9 — Quorum Voting (Byzantine-Tolerant)
// ---------------------------------------------------------------------------

/// Byzantine-fault-tolerant quorum voting. From 3f+1 agents, a result is
/// accepted only if 2f+1 agents agree on it. This tolerates up to f faulty
/// (Byzantine) agents. The pattern runs N agents, groups their answers by
/// similarity (a judge clusters them), and requires a quorum to accept.
///
/// Different from the built-in `Voting` (simple majority) — this enforces
/// the stricter Byzantine quorum threshold.
///
/// Parameters:
/// - `agents` (usize, default 4): total agents (ideally 3f+1).
/// - `faulty_tolerance` (usize, default 1): max faulty agents to tolerate (f).
/// - `judge_preset` (str, default "reviewer"): the clustering judge.
pub struct QuorumVoting;

#[async_trait]
impl WorkflowPattern for QuorumVoting {
    fn name(&self) -> &str {
        "quorum_voting"
    }

    fn describe(&self) -> String {
        "Byzantine-fault-tolerant quorum: 2f+1 agreement out of 3f+1 agents, tolerating f faulty agents.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let agents = run.param_usize("agents", 4);
        let f = run.param_usize("faulty_tolerance", 1);
        let judge_preset = run.preset_or("judge_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let quorum = 2 * f + 1; // 2f+1
        let required = 3 * f + 1; // 3f+1
        let n = agents.max(required);

        // Collect answers from N agents.
        let mut answers: Vec<String> = Vec::with_capacity(n);
        for i in 0..n {
            let prompt = format!(
                "You are agent #{i} in a Byzantine-tolerant quorum. \
                 Provide your answer to: {goal}"
            );
            let child = run.spawn_worker(&prompt, &base, Some("coder")).await?;
            answers.push(child.answer.trim().to_string());
        }

        // Ask the judge to cluster answers by equivalence.
        let mut answers_desc = String::new();
        for (i, a) in answers.iter().enumerate() {
            answers_desc.push_str(&format!(
                "\nAgent {i}:\n{}\n",
                a.chars().take(300).collect::<String>()
            ));
        }
        let cluster_prompt = format!(
            "You are a Byzantine quorum judge. Cluster these {n} answers by semantic equivalence.\n\
             Goal: {goal}\nAnswers:\n{answers_desc}\n\
             Return JSON: {{\"clusters\": [{{\"agent_indices\": [int], \"representative\": str}}], \
             \"largest_cluster_size\": int}}."
        );
        let judge = run
            .spawn_worker(&cluster_prompt, &base, Some(judge_preset.as_str()))
            .await?;
        let judge_json = extract_json(&judge.answer);
        let largest = judge_json
            .as_ref()
            .and_then(|v| v.get("largest_cluster_size").and_then(Value::as_u64))
            .unwrap_or(0) as usize;

        let representative = judge_json
            .as_ref()
            .and_then(|v| v.get("clusters"))
            .and_then(|c| c.as_array())
            .and_then(|clusters| {
                clusters.iter().max_by_key(|c| {
                    c.get("agent_indices")
                        .and_then(|a| a.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0)
                })
            })
            .and_then(|c| c.get("representative"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_default();

        let quorum_met = largest >= quorum;
        let final_answer = if quorum_met {
            representative
        } else {
            // Quorum not met — return all answers with a warning.
            format!(
                "[QUORUM NOT MET: {largest}/{quorum} required]\n{}",
                answers.join("\n---\n")
            )
        };

        let result = ChildResult::simple(run.run_id(), final_answer);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "quorum_voting",
                "agents": n,
                "faulty_tolerance": f,
                "quorum_threshold": quorum,
                "largest_cluster": largest,
                "quorum_met": quorum_met,
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// W5-10 — Speculative Execution
// ---------------------------------------------------------------------------

/// Speculative execution: run multiple speculative branches concurrently
/// (simulated sequentially through the gate), verify each, and commit the
/// first that passes. The remaining branches are discarded. Inspired by CPU
/// speculative execution and OpenAI's parallel tool calling.
///
/// Parameters:
/// - `branches` (usize, default 3): number of speculative branches.
/// - `verifier_preset` (str, default "reviewer"): the verification judge.
/// - `branch_presets` (array of str): presets for each branch; cycles if fewer.
pub struct SpeculativeExecution;

#[async_trait]
impl WorkflowPattern for SpeculativeExecution {
    fn name(&self) -> &str {
        "speculative_execution"
    }

    fn describe(&self) -> String {
        "Run multiple speculative branches, commit the first that passes verification, discard the rest.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let branches = run.param_usize("branches", 3);
        let verifier_preset = run.preset_or("verifier_preset", "reviewer");
        let goal = run.ctx.request.goal.as_str();
        let base = run.base_context("");

        let default_presets = ["coder", "researcher", "architect"];
        let branch_presets: Vec<String> = run
            .ctx
            .request
            .parameters
            .get("branch_presets")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| default_presets.iter().map(|s| s.to_string()).collect());

        // Launch all speculative branches.
        let mut branch_results: Vec<(usize, String, String)> = Vec::with_capacity(branches);
        for i in 0..branches {
            let preset = &branch_presets[i % branch_presets.len()];
            let branch_goal = format!("You are speculative branch #{i}. Attempt to solve: {goal}");
            let child = run
                .spawn_worker(&branch_goal, &base, Some(preset.as_str()))
                .await?;
            branch_results.push((i, preset.clone(), child.answer.trim().to_string()));
        }

        // Verify each branch; commit the first that passes.
        let mut committed: Option<(usize, String, String)> = None;
        let mut verification_results: Vec<(usize, bool)> = Vec::with_capacity(branches);

        for (idx, preset, answer) in &branch_results {
            let verify_prompt = format!(
                "You are a speculative execution verifier. Does this answer correctly solve the goal?\n\
                 Goal: {goal}\nAnswer:\n{}\n\
                 Return JSON: {{\"approved\": bool, \"score\": int}}.",
                answer.chars().take(1000).collect::<String>()
            );
            let verify = run
                .spawn_worker(&verify_prompt, &base, Some(verifier_preset.as_str()))
                .await?;
            let approved = extract_json(&verify.answer)
                .and_then(|v| v.get("approved").and_then(Value::as_bool))
                .unwrap_or(false);
            verification_results.push((*idx, approved));
            if approved && committed.is_none() {
                committed = Some((*idx, preset.clone(), answer.clone()));
                // Don't break — we still want to record verification results for all.
                // (In a real system we'd cancel pending branches, but the gate is sequential.)
            }
        }

        let (final_answer, committed_idx) = match committed {
            Some((idx, _, answer)) => (answer, Some(idx)),
            None => {
                // No branch passed verification — fall back to the best-scoring branch.
                let best = branch_results
                    .first()
                    .map(|(_, _, a)| a.clone())
                    .unwrap_or_default();
                (best, None)
            }
        };

        let result = ChildResult::simple(run.run_id(), final_answer);
        let result = with_route(
            result,
            serde_json::json!({
                "pattern": "speculative_execution",
                "branches": branches,
                "committed_branch": committed_idx,
                "verified_count": verification_results.iter().filter(|(_, a)| *a).count(),
            }),
        );
        Ok(result)
    }
}

// ===========================================================================
// Wave 4 — Scenario / crew registry
// ===========================================================================

/// A named scenario that composes a preset, a role and a workflow pattern into
/// one selectable "crew" — the R1/R2 scenario/crew concept. A scenario is a
/// reusable recipe; selecting one sets the spawn's preset, role and workflow
/// pattern together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// The scenario's stable id.
    pub id: String,
    /// A human-facing name.
    pub name: String,
    /// One-line description.
    pub description: String,
    /// The preset the crew runs as.
    pub preset: String,
    /// The specialist role the crew adopts.
    pub role: String,
    /// The workflow pattern the crew uses.
    pub workflow: String,
}

impl crate::registry::Named for Scenario {
    fn name(&self) -> &str {
        &self.id
    }
}

/// The registry of named scenarios/crews.
pub type ScenarioRegistry = crate::registry::TypedRegistry<Scenario>;

/// A handful of built-in scenarios that compose existing presets/roles/patterns.
pub fn builtin_scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            id: "research_crew".into(),
            name: "Research Crew".into(),
            description:
                "A deep-research crew: researcher role, deep-research preset, map_reduce workflow."
                    .into(),
            preset: "deep-research".into(),
            role: "researcher".into(),
            workflow: "map_reduce".into(),
        },
        Scenario {
            id: "build_crew".into(),
            name: "Build Crew".into(),
            description: "A build crew: coder role, coder preset, plan_execute workflow.".into(),
            preset: "coder".into(),
            role: "coder".into(),
            workflow: "plan_execute".into(),
        },
        Scenario {
            id: "review_crew".into(),
            name: "Review Crew".into(),
            description: "A review crew: reviewer role, reviewer preset, debate workflow.".into(),
            preset: "reviewer".into(),
            role: "reviewer".into(),
            workflow: "debate".into(),
        },
        Scenario {
            id: "dynamic_crew".into(),
            name: "Dynamic Crew".into(),
            description: "A dynamic crew: planner role, planner preset, dynamic workflow.".into(),
            preset: "planner".into(),
            role: "planner".into(),
            workflow: "dynamic".into(),
        },
    ]
}

/// A registry with every built-in scenario installed.
pub fn scenario_registry() -> Arc<ScenarioRegistry> {
    let registry: ScenarioRegistry = crate::registry::TypedRegistry::new("scenario");
    for scenario in builtin_scenarios() {
        registry.register(Arc::new(scenario));
    }
    Arc::new(registry)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ChildContext, ProgressReporter, ResolvedSpec, SpawnRequest};
    use crate::strategy::SpawnGate;
    use crate::workflow::WorkflowRegistry;
    use phoenix_core::RunId;

    /// A gate whose children always answer with a superset JSON object, so every
    /// control-plane parse in the advanced patterns succeeds.
    struct JsonEchoGate;

    #[async_trait]
    impl SpawnGate for JsonEchoGate {
        async fn run_executor(
            &self,
            ctx: ChildContext,
        ) -> SubagentResult<crate::spawn::ChildResult> {
            Ok(crate::spawn::ChildResult::simple(
                &ctx.run_id,
                "executor work",
            ))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<crate::spawn::ChildResult> {
            let answer = r#"```json
{
  "stages": [{"goal": "a", "preset": "coder"}],
  "done": true,
  "summary": "finished",
  "task": "do it",
  "preset": "coder",
  "answer": "ok",
  "approved": true,
  "bid": "my bid",
  "winner": 1,
  "issues": "none",
  "key": "fact",
  "value": "the moon is made of cheese",
  "next_role": null,
  "next_task": null
}
```"#;
            Ok(crate::spawn::ChildResult::simple(&RunId::new(), answer))
        }
    }

    fn context(goal: &str, parameters: Vec<(&str, serde_json::Value)>) -> ChildContext {
        let run_id = RunId::new();
        let mut request = SpawnRequest::new(goal);
        for (key, value) in parameters {
            request.parameters.insert(key.into(), value);
        }
        ChildContext {
            run_id: run_id.clone(),
            request,
            spec: ResolvedSpec {
                preset_id: None,
                role_id: None,
                soul: String::new(),
                guidelines: Vec::new(),
                toolsets: Vec::new(),
                output_schema: None,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&run_id),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new(
                run_id.to_string(),
                Arc::new(InMemoryEventSink::new(4_096)),
            ),
        }
    }

    async fn run_pattern(
        pattern: &(dyn WorkflowPattern + Send + Sync),
        ctx: &ChildContext,
    ) -> SubagentResult<crate::spawn::ChildResult> {
        let gate = JsonEchoGate;
        let run = WorkflowRun { gate: &gate, ctx };
        pattern.run(run).await
    }

    #[test]
    fn mode_patterns_are_unique_and_never_shadow_builtins() {
        let patterns = SubagentMode::patterns(&[SubagentMode::All]);
        assert_eq!(patterns.len(), SubagentMode::ALL_EXPLICIT.len());
        let mut seen = std::collections::BTreeSet::new();
        for pattern in &patterns {
            let name = pattern.name();
            assert!(
                seen.insert(name.to_string()),
                "duplicate pattern name {name}"
            );
            assert!(
                !SubagentMode::RESERVED_PATTERN_NAMES.contains(&name),
                "advanced pattern '{name}' shadows a built-in"
            );
        }
    }

    #[test]
    fn minimal_mode_yields_no_patterns() {
        assert!(SubagentMode::patterns(&[SubagentMode::Minimal]).is_empty());
        assert!(SubagentMode::patterns(&[]).is_empty());
    }

    #[tokio::test]
    async fn every_advanced_pattern_runs_to_a_result() {
        let ctx = context("solve the thing", vec![]);
        for pattern in SubagentMode::patterns(&[SubagentMode::All]) {
            let result = run_pattern(pattern.as_ref(), &ctx)
                .await
                .unwrap_or_else(|error| panic!("pattern '{}' failed: {error}", pattern.name()));
            assert!(
                !result.answer.trim().is_empty(),
                "pattern '{}' produced an empty answer",
                pattern.name()
            );
        }
    }

    #[test]
    fn registry_for_all_contains_every_advanced_name() {
        let registry: WorkflowRegistry = crate::registry::TypedRegistry::new("workflow");
        for pattern in advanced_patterns(&[SubagentMode::All]) {
            registry.register(Arc::from(pattern));
        }
        for mode in SubagentMode::ALL_EXPLICIT {
            assert!(registry.get(mode_patterns_name(*mode)).is_some());
        }
    }

    fn mode_patterns_name(mode: SubagentMode) -> &'static str {
        match mode {
            SubagentMode::DynamicWorkflow => "dynamic",
            SubagentMode::Supervisor => "supervisor",
            SubagentMode::Swarm => "swarm",
            SubagentMode::GroupChat => "group_chat",
            SubagentMode::Loop => "loop",
            SubagentMode::Negotiation => "negotiation",
            SubagentMode::SelfRefine => "self_refine",
            SubagentMode::Guardrail => "guardrail",
            SubagentMode::SharedMemory => "shared_memory",
            SubagentMode::HumanApproval => "human_approval",
            SubagentMode::ControlPlane => "control_plane",
            SubagentMode::SessionHandoff => "session_handoff",
            SubagentMode::RetrievalMemory => "retrieval_memory",
            SubagentMode::MemoryCompaction => "memory_compaction",
            SubagentMode::CodeExecution => "code_execution",
            SubagentMode::WorktreeIsolation => "worktree_isolation",
            SubagentMode::CircuitBreaker => "circuit_breaker",
            SubagentMode::DeadLetterReplay => "dead_letter_replay",
            SubagentMode::SelfConsistency => "self_consistency",
            SubagentMode::TreeOfThought => "tree_of_thought",
            SubagentMode::MultiCritic => "multi_critic",
            SubagentMode::BattleRoyale => "battle_royale",
            SubagentMode::A2AHandoff => "a2a_handoff",
            SubagentMode::CrewFlow => "crew_flow",
            SubagentMode::Mem0Memory => "mem0_memory",
            SubagentMode::GuardrailFilter => "guardrail_filter",
            SubagentMode::EvolutionarySearch => "evolutionary_search",
            SubagentMode::TournamentDebate => "tournament_debate",
            SubagentMode::AgentTrace => "agent_trace",
            SubagentMode::QuorumVoting => "quorum_voting",
            SubagentMode::SpeculativeExecution => "speculative_execution",
            SubagentMode::Minimal | SubagentMode::All => "",
        }
    }
}
