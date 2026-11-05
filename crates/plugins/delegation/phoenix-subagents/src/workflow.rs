//! Dynamic workflows built **only** on subagents.
//!
//! Every pattern here composes children through the [`SpawnGate`] — no direct
//! model calls, no second executor, no storage of its own. A workflow run *is*
//! a subagent run: it costs a budget slot, inherits lineage, is cancellable,
//! resumable and journaled like any other child. That is the whole point: the
//! orchestration layer is made of the same parts it orchestrates.
//!
//! The pattern catalog follows the taxonomy the field converged on —
//! Anthropic's building-effective-agents patterns (prompt chaining, routing,
//! parallelization, orchestrator–workers, evaluator–optimizer), the swarm
//! patterns Phoenix's platform document names (goal DAG, sequential and
//! concurrent workflows), and the panel patterns (debate, voting, arena
//! judging, plan-and-execute, hierarchical teams, handoff chains, blackboard,
//! reflexion) that CrewAI, AutoGen and LangGraph popularized:
//!
//! | Pattern | Shape | Typical use |
//! |---|---|---|
//! | [`SequentialPipeline`] | A → B → C, each sees the last output | staged transforms |
//! | [`ParallelFanOut`] | N workers → merge | independent subquestions |
//! | [`MapReduce`] | fan-out → one reducer over all answers | summarizing many sources |
//! | [`RouterPattern`] | classifier child → one specialist | triage |
//! | [`OrchestratorWorkers`] | decomposer → workers → synthesizer (dynamic) | open-ended goals |
//! | [`EvaluatorOptimizer`] | generator ⇄ evaluator loop until pass | quality gates |
//! | [`PlanExecute`] | planner → ordered steps → report | multi-step delivery |
//! | [`HierarchicalTeams`] | manager → team children (each a nested workflow) | large goals |
//! | [`Debate`] | N positions × R rounds → judge | contested questions |
//! | [`Voting`] | N answers → judge picks | reliability |
//! | [`Arena`] | N competitors on different presets → judge ranks all | best-output contests |
//! | [`HandoffChain`] | each child may transfer to the next | specialist relays |
//! | [`Blackboard`] | contributors append to shared state → moderator ends it | converging research |
//! | [`Reflexion`] | draft → critique → refined draft | single-worker polish |
//! | [`DagWorkflow`] | dependency graph, ready nodes run concurrently | build-like graphs |
//!
//! Usage: spawn with `strategy = "workflow"` and a `workflow` parameter naming
//! the pattern (registered in the runtime's strategy registry as `workflow`).
//! Every pattern reads its knobs from the request's `parameters` map and
//! degrades to a sensible default when a knob is absent.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::RunId;
use serde_json::Value;

use crate::error::{SubagentError, SubagentResult};
use crate::registry::{Named, TypedRegistry};
use crate::spawn::{ChildContext, ChildResult, SpawnRequest};
use crate::strategy::{DelegationStrategy, SpawnGate};

/// The default preset a control-plane child (router, planner, judge) runs as.
const CONTROL_PRESET: &str = "planner";
/// The default preset a judging child runs as.
const JUDGE_PRESET: &str = "reviewer";

/// One workflow execution: the gate to compose children through and the
/// workflow run's own context (its request carries the pattern's knobs).
#[derive(Clone, Copy)]
pub struct WorkflowRun<'a> {
    pub gate: &'a dyn SpawnGate,
    pub ctx: &'a ChildContext,
}

impl WorkflowRun<'_> {
    /// The workflow run's id.
    pub fn run_id(&self) -> &RunId {
        &self.ctx.run_id
    }

    /// A named knob from the request parameters, as a string.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.ctx
            .request
            .parameters
            .get(name)
            .and_then(Value::as_str)
    }

    /// A named knob from the request parameters, as JSON.
    pub fn param_value(&self, name: &str) -> Option<&Value> {
        self.ctx.request.parameters.get(name)
    }

    /// A numeric knob with a default.
    pub fn param_usize(&self, name: &str, default: usize) -> usize {
        self.ctx
            .request
            .parameters
            .get(name)
            .and_then(Value::as_u64)
            .map(|value| value.max(1) as usize)
            .unwrap_or(default)
    }

    /// A preset knob with a default.
    pub fn preset_or(&self, name: &str, default: &str) -> String {
        self.param(name)
            .map(str::to_string)
            .unwrap_or_else(|| default.to_string())
    }

    /// The goal and context every worker starts from.
    pub fn base_context(&self, extra: &str) -> String {
        let mut context = self.ctx.request.context.clone();
        if !extra.is_empty() {
            if !context.trim().is_empty() {
                context.push_str("\n\n");
            }
            context.push_str(extra);
        }
        context
    }

    /// Spawn one worker child and await its answer.
    pub async fn spawn_worker(
        &self,
        goal: &str,
        context: &str,
        preset: Option<&str>,
    ) -> SubagentResult<ChildResult> {
        let mut request = SpawnRequest::new(goal).with_context(context);
        request.owner = self.ctx.request.owner.clone();
        request.toolsets = self.ctx.request.toolsets.clone();
        request.group = Some(
            self.ctx
                .request
                .group
                .clone()
                .unwrap_or_else(|| "workflow".into()),
        );
        if let Some(preset) = preset {
            request = request.as_preset(preset);
        }
        self.gate.spawn_child(self.ctx, request).await
    }

    /// Spawn several workers and await them in order (per-slot errors).
    pub async fn spawn_workers(
        &self,
        workers: Vec<(String, String, Option<String>)>,
    ) -> Vec<SubagentResult<ChildResult>> {
        let mut outcomes = Vec::with_capacity(workers.len());
        for (goal, context, preset) in workers {
            outcomes.push(self.spawn_worker(&goal, &context, preset.as_deref()).await);
        }
        outcomes
    }

    /// Report the route a workflow produced, merged over the executor's.
    fn report(&self, result: &mut ChildResult, extra: Value) {
        let mut report = match result.route_report.take() {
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
        if let Some(object) = report.as_object_mut() {
            object.insert(
                "workflow".into(),
                Value::String(
                    self.ctx
                        .request
                        .strategy
                        .clone()
                        .unwrap_or_else(|| "workflow".into()),
                ),
            );
        }
        result.route_report = Some(report);
    }
}

/// The workflow pattern port. Implementations must be deterministic for a
/// given scripted environment and must compose children **only** through the
/// gate.
#[async_trait]
pub trait WorkflowPattern: Send + Sync {
    /// Run the pattern; the returned result is what the workflow run's parent
    /// collects.
    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult>;

    /// The pattern's stable registry name.
    fn name(&self) -> &str;

    /// Whether the pattern composes children of its own (inventory metadata).
    fn composes_children(&self) -> bool {
        false
    }

    /// One user-facing line; never sent to the model.
    fn describe(&self) -> String {
        String::new()
    }
}

impl Named for Box<dyn WorkflowPattern> {
    fn name(&self) -> &str {
        (**self).name()
    }
}

/// The registry of workflow patterns.
pub type WorkflowRegistry = TypedRegistry<Box<dyn WorkflowPattern>>;

/// Extract the first balanced JSON object from a child's reply. Control-plane
/// children are instructed to answer with one JSON object; models wrap them in
/// prose or fences, so the extractor tolerates both.
pub fn extract_json(text: &str) -> Option<Value> {
    let bytes = text.as_bytes();
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        match byte {
            b'\\' if in_string => {
                escaped = !escaped;
                continue;
            }
            b'"' if !escaped => in_string = !in_string,
            b'{' if !in_string => depth += 1,
            b'}' if !in_string => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return serde_json::from_str(&text[start..=index]).ok();
                }
            }
            _ => {}
        }
        escaped = false;
    }
    None
}

/// The JSON object a control-plane child answered with, or a named refusal.
fn control_json(reply: &ChildResult, role: &str) -> SubagentResult<Value> {
    extract_json(&reply.answer).ok_or_else(|| SubagentError::ExecutionFailed {
        run_id: reply.run_id.clone(),
        message: format!("the {role} child answered without the required JSON object"),
    })
}

// ---------------------------------------------------------------------------
// The built-in patterns
// ---------------------------------------------------------------------------

/// Sequential prompt chaining: every stage sees the previous stage's answer.
pub struct SequentialPipeline;

#[async_trait]
impl WorkflowPattern for SequentialPipeline {
    fn name(&self) -> &str {
        "sequential"
    }

    fn describe(&self) -> String {
        "Stages run in order; each stage's answer feeds the next.".into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let stages = run
            .param_value("stages")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SubagentError::InvalidRequest(
                    "the sequential workflow requires a 'stages' array parameter".into(),
                )
            })?;
        if stages.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the sequential workflow received an empty 'stages' array".into(),
            ));
        }
        let mut carried = run.ctx.request.context.clone();
        let mut transcript = Vec::with_capacity(stages.len());
        for (index, stage) in stages.iter().enumerate() {
            let goal = stage
                .as_str()
                .map(str::to_string)
                .or_else(|| {
                    stage
                        .get("goal")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("Stage {}", index + 1));
            let preset = stage
                .get("preset")
                .and_then(Value::as_str)
                .map(str::to_string);
            let worker = run
                .spawn_worker(
                    &goal,
                    &format!(
                        "{}\n\nWork from the previous stage's output:\n{}",
                        run.ctx.request.context,
                        if carried.trim().is_empty() {
                            "(nothing yet)"
                        } else {
                            carried.trim()
                        }
                    ),
                    preset.as_deref(),
                )
                .await?;
            transcript.push(format!("stage {}: {}", index + 1, worker.answer.trim()));
            carried = worker.answer.clone();
        }
        let mut result = ChildResult::simple(run.run_id(), carried);
        result.route_report = Some(serde_json::json!({
            "pattern": "sequential",
            "stages": transcript,
        }));
        Ok(result)
    }
}

/// Parallel fan-out with a merge child: independent workers, one synthesizer.
pub struct ParallelFanOut;

#[async_trait]
impl WorkflowPattern for ParallelFanOut {
    fn name(&self) -> &str {
        "parallel"
    }

    fn describe(&self) -> String {
        "Workers run concurrently on split questions; a merge child synthesizes.".into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let branches = tasks_of(run.param_value("tasks"), run.ctx)?;
        let workers: Vec<(String, String, Option<String>)> = branches
            .iter()
            .map(|task| {
                (
                    task.goal.clone(),
                    run.base_context(&task.context),
                    task.preset.clone(),
                )
            })
            .collect();
        let outcomes = run.spawn_workers(workers).await;
        let mut sections = Vec::with_capacity(outcomes.len());
        let mut failures = 0;
        for (index, outcome) in outcomes.into_iter().enumerate() {
            match outcome {
                Ok(child) => sections.push(format!(
                    "== worker {} ==\n{}",
                    index + 1,
                    child.answer.trim()
                )),
                Err(error) => {
                    failures += 1;
                    sections.push(format!("== worker {} ==\nfailed: {error}", index + 1));
                }
            }
        }
        let merge = run
            .spawn_worker(
                &format!(
                    "Merge the workers' answers into one response for: {}",
                    run.ctx.request.goal
                ),
                &run.base_context(&sections.join("\n\n")),
                Some(&run.preset_or("merge_preset", CONTROL_PRESET)),
            )
            .await?;
        let mut result = ChildResult::simple(run.run_id(), merge.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "parallel",
                "workers": sections.len(),
                "failures": failures,
            }),
        );
        Ok(result)
    }
}

/// Map-reduce: the fan-out pattern's explicit reduce form (the reducer sees
/// every answer and is told to reduce, not merely merge).
pub struct MapReduce;

#[async_trait]
impl WorkflowPattern for MapReduce {
    fn name(&self) -> &str {
        "map_reduce"
    }

    fn describe(&self) -> String {
        "Map workers over the parts; one reducer child reduces all answers.".into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let parts = run
            .param_value("parts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if parts.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the map_reduce workflow requires a 'parts' array parameter".into(),
            ));
        }
        let mut answers = Vec::with_capacity(parts.len());
        let mut failures = 0;
        for (index, part) in parts.iter().enumerate() {
            let goal = part
                .as_str()
                .map(str::to_string)
                .or_else(|| part.get("goal").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| format!("Part {}", index + 1));
            let preset = part
                .get("preset")
                .and_then(Value::as_str)
                .map(str::to_string);
            match run
                .spawn_worker(&goal, &run.base_context(""), preset.as_deref())
                .await
            {
                Ok(child) => answers.push(child.answer.trim().to_string()),
                Err(_) => failures += 1,
            }
        }
        if answers.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "every map worker failed; nothing to reduce".into(),
            });
        }
        let numbered: Vec<String> = answers
            .iter()
            .enumerate()
            .map(|(index, answer)| format!("[{}] {}", index + 1, answer))
            .collect();
        let reducer = run
            .spawn_worker(
                &format!(
                    "Reduce these {} mapped answers into one answer for: {}",
                    answers.len(),
                    run.ctx.request.goal
                ),
                &run.base_context(&numbered.join("\n\n")),
                Some(&run.preset_or("reduce_preset", CONTROL_PRESET)),
            )
            .await?;
        let mut result = ChildResult::simple(run.run_id(), reducer.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "map_reduce",
                "mapped": answers.len(),
                "failures": failures,
            }),
        );
        Ok(result)
    }
}

/// Routing: one classifier child picks the specialist, one worker runs.
pub struct RouterPattern;

#[async_trait]
impl WorkflowPattern for RouterPattern {
    fn name(&self) -> &str {
        "router"
    }

    fn describe(&self) -> String {
        "A classifier child routes the task to one specialist child.".into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let router = run
            .spawn_worker(
                &format!(
                    "Classify this task and pick the specialist preset for it: {}. Answer with \
                     one JSON object: {{\"preset\": \"<preset id>\", \"reason\": \"<why>\"}}. \
                     Available presets: {}.",
                    run.ctx.request.goal,
                    run.param("presets").unwrap_or("the registered panel")
                ),
                &run.base_context(""),
                Some(&run.preset_or("router_preset", CONTROL_PRESET)),
            )
            .await?;
        let choice = control_json(&router, "router")?;
        let preset = choice
            .get("preset")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| run.preset_or("fallback_preset", "general"));
        let reason = choice
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("unspecified")
            .to_string();
        let worker = run
            .spawn_worker(&run.ctx.request.goal, &run.base_context(""), Some(&preset))
            .await?;
        let mut result = ChildResult::simple(run.run_id(), worker.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "router",
                "routed_to": preset,
                "reason": reason,
            }),
        );
        Ok(result)
    }
}

/// Orchestrator–workers: a decomposer child plans the subtasks at runtime
/// (the dynamic workflow), workers run them, a synthesizer merges.
pub struct OrchestratorWorkers;

#[async_trait]
impl WorkflowPattern for OrchestratorWorkers {
    fn name(&self) -> &str {
        "orchestrator"
    }

    fn describe(&self) -> String {
        "A decomposer child splits the goal at runtime; workers run the parts; one synthesizes."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_workers = run.param_usize("max_workers", 6);
        let decomposer = run
            .spawn_worker(
                &format!(
                    "Decompose this goal into at most {max_workers} concrete subtasks: {}. Answer \
                     with one JSON object: {{\"subtasks\": [{{\"goal\": \"...\", \"context\": \
                     \"...\", \"preset\": \"...\"}}]}}.",
                    run.ctx.request.goal
                ),
                &run.base_context(""),
                Some(&run.preset_or("orchestrator_preset", CONTROL_PRESET)),
            )
            .await?;
        let plan = control_json(&decomposer, "orchestrator")?;
        let subtasks: Vec<WorkerTask> = plan
            .get("subtasks")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(max_workers)
                    .filter_map(|item| serde_json::from_value(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        if subtasks.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the orchestrator produced no usable subtasks".into(),
            });
        }
        let workers: Vec<(String, String, Option<String>)> = subtasks
            .iter()
            .map(|task| {
                (
                    task.goal.clone(),
                    run.base_context(&task.context),
                    task.preset.clone(),
                )
            })
            .collect();
        let outcomes = run.spawn_workers(workers).await;
        let mut sections = Vec::with_capacity(outcomes.len());
        let mut failures = 0;
        for (task, outcome) in subtasks.iter().zip(outcomes) {
            match outcome {
                Ok(child) => sections.push(format!("== {} ==\n{}", task.goal, child.answer.trim())),
                Err(error) => {
                    failures += 1;
                    sections.push(format!("== {} ==\nfailed: {error}", task.goal));
                }
            }
        }
        let synthesizer = run
            .spawn_worker(
                &format!(
                    "Synthesize the workers' results into one answer for: {}",
                    run.ctx.request.goal
                ),
                &run.base_context(&sections.join("\n\n")),
                Some(&run.preset_or("synthesizer_preset", CONTROL_PRESET)),
            )
            .await?;
        let mut result = ChildResult::simple(run.run_id(), synthesizer.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "orchestrator",
                "subtasks": sections.len(),
                "failures": failures,
            }),
        );
        Ok(result)
    }
}

/// One worker task inside a fan-out family of patterns.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct WorkerTask {
    pub goal: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub preset: Option<String>,
}

fn tasks_of(value: Option<&Value>, ctx: &ChildContext) -> SubagentResult<Vec<WorkerTask>> {
    let tasks: Vec<WorkerTask> = value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(goal) => Some(WorkerTask {
                        goal: goal.clone(),
                        context: String::new(),
                        preset: None,
                    }),
                    other => serde_json::from_value(other.clone()).ok(),
                })
                .collect()
        })
        .unwrap_or_default();
    if tasks.is_empty() {
        // No explicit split: the goal itself is the single task.
        return Ok(vec![WorkerTask {
            goal: ctx.request.goal.clone(),
            context: ctx.request.context.clone(),
            preset: None,
        }]);
    }
    Ok(tasks)
}

/// Evaluator–optimizer: a generator is critiqued in a loop until it passes or
/// the round budget runs out; the best attempt is returned either way.
pub struct EvaluatorOptimizer;

#[async_trait]
impl WorkflowPattern for EvaluatorOptimizer {
    fn name(&self) -> &str {
        "evaluator_optimizer"
    }

    fn describe(&self) -> String {
        "Generate, critique, refine — loop until the evaluator passes the answer.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_rounds = run.param_usize("max_rounds", 3);
        let generator = run.preset_or("generator_preset", "coder");
        let evaluator = run.preset_or("evaluator_preset", JUDGE_PRESET);
        let mut feedback = String::new();
        let mut best: Option<ChildResult> = None;
        for round in 1..=max_rounds {
            if run.ctx.cancelled() {
                return Err(SubagentError::Cancelled(run.run_id().to_string()));
            }
            let context = if feedback.is_empty() {
                run.base_context("")
            } else {
                run.base_context(&format!(
                    "The previous attempt was rejected. Address this feedback:\n{feedback}"
                ))
            };
            let draft = run
                .spawn_worker(&run.ctx.request.goal, &context, Some(&generator))
                .await?;
            let verdict = run
                .spawn_worker(
                    &format!(
                        "Evaluate this answer against the goal. Answer with one JSON object: \
                         {{\"pass\": true|false, \"feedback\": \"<what to fix>\"}}"
                    ),
                    &run.base_context(&format!(
                        "Goal: {}\n\nAnswer:\n{}",
                        run.ctx.request.goal,
                        draft.answer.trim()
                    )),
                    Some(&evaluator),
                )
                .await?;
            let verdict = control_json(&verdict, "evaluator")?;
            let passed = verdict
                .get("pass")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            feedback = verdict
                .get("feedback")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            best = Some(draft);
            if passed {
                let mut result = best.expect("the draft was just stored");
                run.report(
                    &mut result,
                    serde_json::json!({
                        "pattern": "evaluator_optimizer",
                        "rounds": round,
                        "passed": true,
                    }),
                );
                return Ok(result);
            }
        }
        let mut result = best.ok_or_else(|| SubagentError::ExecutionFailed {
            run_id: run.run_id().to_string(),
            message: "the generator never produced an answer".into(),
        })?;
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "evaluator_optimizer",
                "rounds": max_rounds,
                "passed": false,
                "last_feedback": feedback,
            }),
        );
        Ok(result)
    }
}

/// Plan-and-execute: a planner child produces ordered steps; each step sees
/// the outputs before it; a reporter closes.
pub struct PlanExecute;

#[async_trait]
impl WorkflowPattern for PlanExecute {
    fn name(&self) -> &str {
        "plan_execute"
    }

    fn describe(&self) -> String {
        "A planner child orders the steps; executors run them in sequence.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_steps = run.param_usize("max_steps", 8);
        let planner = run
            .spawn_worker(
                &format!(
                    "Plan this goal as ordered, concrete steps: {}. Answer with one JSON object: \
                     {{\"steps\": [{{\"goal\": \"...\", \"preset\": \"...\"}}]}}.",
                    run.ctx.request.goal
                ),
                &run.base_context(""),
                Some(&run.preset_or("planner_preset", CONTROL_PRESET)),
            )
            .await?;
        let plan = control_json(&planner, "planner")?;
        let steps: Vec<WorkerTask> = plan
            .get("steps")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(max_steps)
                    .filter_map(|item| serde_json::from_value(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        if steps.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the planner produced no steps".into(),
            });
        }
        let mut done: Vec<String> = Vec::with_capacity(steps.len());
        for (index, step) in steps.iter().enumerate() {
            let context = run.base_context(&format!(
                "Plan step {} of {}.\nCompleted so far:\n{}",
                index + 1,
                steps.len(),
                if done.is_empty() {
                    "(nothing yet)".into()
                } else {
                    done.join("\n")
                }
            ));
            let worker = run
                .spawn_worker(&step.goal, &context, step.preset.as_deref())
                .await?;
            done.push(format!("step {}: {}", index + 1, worker.answer.trim()));
        }
        let reporter = run
            .spawn_worker(
                &format!(
                    "Report the outcome of the plan for: {}",
                    run.ctx.request.goal
                ),
                &run.base_context(&done.join("\n\n")),
                Some(&run.preset_or("reporter_preset", CONTROL_PRESET)),
            )
            .await?;
        let mut result = ChildResult::simple(run.run_id(), reporter.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "plan_execute",
                "steps": steps.len(),
            }),
        );
        Ok(result)
    }
}

/// Hierarchical teams: a manager child splits the goal into teams; each team
/// is itself a nested workflow child, so depth does the recursion.
pub struct HierarchicalTeams;

#[async_trait]
impl WorkflowPattern for HierarchicalTeams {
    fn name(&self) -> &str {
        "hierarchical"
    }

    fn describe(&self) -> String {
        "A manager child forms teams; each team runs as its own nested workflow.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let manager = run
            .spawn_worker(
                &format!(
                    "Split this goal into at most 3 teams of tasks: {}. Answer with one JSON \
                     object: {{\"teams\": [{{\"name\": \"...\", \"tasks\": [\"...\"]}}]}}.",
                    run.ctx.request.goal
                ),
                &run.base_context(""),
                Some(&run.preset_or("manager_preset", CONTROL_PRESET)),
            )
            .await?;
        let plan = control_json(&manager, "manager")?;
        let teams: Vec<(String, Vec<String>)> = plan
            .get("teams")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .take(3)
                    .filter_map(|team| {
                        let name = team.get("name").and_then(Value::as_str)?.to_string();
                        let tasks: Vec<String> = team
                            .get("tasks")
                            .and_then(Value::as_array)?
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect();
                        Some((name, tasks))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if teams.is_empty() {
            return Err(SubagentError::ExecutionFailed {
                run_id: run.run_id().to_string(),
                message: "the manager produced no teams".into(),
            });
        }
        let mut reports = Vec::with_capacity(teams.len());
        let mut failures = 0;
        for (name, tasks) in &teams {
            let mut request = SpawnRequest::new(format!("Team {name}: complete the team's tasks"));
            request.context = run.base_context(&format!("Team tasks:\n{}", tasks.join("\n")));
            request.owner = run.ctx.request.owner.clone();
            request.group = run.ctx.request.group.clone();
            request
                .parameters
                .insert("workflow".into(), Value::String("parallel".into()));
            request.parameters.insert(
                "tasks".into(),
                serde_json::to_value(tasks).unwrap_or_default(),
            );
            match run.gate.spawn_child(run.ctx, request).await {
                Ok(child) => reports.push(format!("== team {name} ==\n{}", child.answer.trim())),
                Err(error) => {
                    failures += 1;
                    reports.push(format!("== team {name} ==\nfailed: {error}"));
                }
            }
        }
        let synthesizer = run
            .spawn_worker(
                &format!("Combine the teams' reports for: {}", run.ctx.request.goal),
                &run.base_context(&reports.join("\n\n")),
                Some(&run.preset_or("synthesizer_preset", CONTROL_PRESET)),
            )
            .await?;
        let mut result = ChildResult::simple(run.run_id(), synthesizer.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "hierarchical",
                "teams": teams.len(),
                "failures": failures,
            }),
        );
        Ok(result)
    }
}

/// Multi-agent debate: positions argue for R rounds, a judge decides.
pub struct Debate;

#[async_trait]
impl WorkflowPattern for Debate {
    fn name(&self) -> &str {
        "debate"
    }

    fn describe(&self) -> String {
        "Debaters argue in rounds; a judge child picks the winning position.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let debaters = run.param_usize("debaters", 2);
        let rounds = run.param_usize("rounds", 2);
        let mut positions: Vec<String> = (0..debaters).map(|_| String::new()).collect();
        for round in 1..=rounds {
            // Snapshot the positions first: every debater argues against the
            // round's opening state, not against live edits.
            let snapshot = positions.clone();
            for (index, position) in positions.iter_mut().enumerate() {
                let others: Vec<String> = snapshot
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(other, text)| format!("debater {}: {}", other + 1, text))
                    .collect();
                let context = run.base_context(&format!(
                    "Round {round} of {rounds}. Other positions so far:\n{}",
                    if others.is_empty() {
                        "(none yet — open the argument)".into()
                    } else {
                        others.join("\n")
                    }
                ));
                let reply = run
                    .spawn_worker(
                        &format!(
                            "Argue your position on: {} (debater {} of {debaters})",
                            run.ctx.request.goal,
                            index + 1
                        ),
                        &context,
                        None,
                    )
                    .await?;
                *position = reply.answer.trim().to_string();
            }
        }
        let transcript: Vec<String> = positions
            .iter()
            .enumerate()
            .map(|(index, text)| format!("debater {}: {}", index + 1, text))
            .collect();
        let judge = run
            .spawn_worker(
                &format!(
                    "Judge the debate. Answer with one JSON object: {{\"winner\": <debater \
                     number>, \"verdict\": \"<why>\"}}"
                ),
                &run.base_context(&transcript.join("\n\n")),
                Some(&run.preset_or("judge_preset", JUDGE_PRESET)),
            )
            .await?;
        let verdict = control_json(&judge, "judge")?;
        let winner = verdict
            .get("winner")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .saturating_sub(1) as usize;
        let answer = positions
            .get(winner)
            .cloned()
            .unwrap_or_else(|| judge.answer.clone());
        let mut result = ChildResult::simple(run.run_id(), answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "debate",
                "rounds": rounds,
                "winner": winner + 1,
                "verdict": verdict.get("verdict"),
                "transcript": transcript,
            }),
        );
        Ok(result)
    }
}

/// Voting: N children answer independently, a judge child picks the best.
pub struct Voting;

#[async_trait]
impl WorkflowPattern for Voting {
    fn name(&self) -> &str {
        "voting"
    }

    fn describe(&self) -> String {
        "N independent answers; a judge child selects the most reliable one.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }
    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let voters = run.param_usize("voters", 3);
        let mut outcomes = Vec::with_capacity(voters);
        for index in 0..voters {
            outcomes.push(
                run.spawn_worker(
                    &run.ctx.request.goal,
                    &run.base_context(&format!("You are voter {} of {voters}.", index + 1)),
                    None,
                )
                .await,
            );
        }
        let answers: Vec<String> = outcomes
            .into_iter()
            .enumerate()
            .map(|(index, outcome)| match outcome {
                Ok(child) => child.answer.trim().to_string(),
                Err(error) => format!("(voter {} failed: {error})", index + 1),
            })
            .collect();
        let ballot: Vec<String> = answers
            .iter()
            .enumerate()
            .map(|(index, answer)| format!("[{}] {}", index + 1, answer))
            .collect();
        let judge = run
            .spawn_worker(
                &format!(
                    "Pick the most reliable answer. Answer with one JSON object: \
                     {{\"winner\": <answer number>, \"reason\": \"<why>\"}}"
                ),
                &run.base_context(&ballot.join("\n\n")),
                Some(&run.preset_or("judge_preset", JUDGE_PRESET)),
            )
            .await?;
        let verdict = control_json(&judge, "judge")?;
        let winner = verdict
            .get("winner")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .saturating_sub(1) as usize;
        let answer = answers.get(winner).cloned().unwrap_or_default();
        let mut result = ChildResult::simple(run.run_id(), answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "voting",
                "voters": voters,
                "winner": winner + 1,
                "reason": verdict.get("reason"),
            }),
        );
        Ok(result)
    }
}

/// The arena: N competitors on named presets, a judge scores every entry, the
/// best answer wins and the full scoreboard is in the report.
pub struct Arena;

#[async_trait]
impl WorkflowPattern for Arena {
    fn name(&self) -> &str {
        "arena"
    }

    fn describe(&self) -> String {
        "Competitors on different presets answer the same goal; a judge ranks them all.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let competitors: Vec<String> = run
            .param_value("competitors")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_else(|| vec!["deep-research".into(), "planner".into(), "coder".into()]);
        if competitors.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the arena needs at least one competitor preset".into(),
            ));
        }
        let mut entries: Vec<(String, ChildResult)> = Vec::with_capacity(competitors.len());
        for (index, preset) in competitors.iter().enumerate() {
            let outcome = run
                .spawn_worker(
                    &run.ctx.request.goal,
                    &run.base_context(&format!(
                        "You are competitor {} of {} running as '{preset}'.",
                        index + 1,
                        competitors.len()
                    )),
                    Some(preset),
                )
                .await;
            match outcome {
                Ok(child) => entries.push((preset.clone(), child)),
                Err(error) => {
                    return Err(SubagentError::ExecutionFailed {
                        run_id: run.run_id().to_string(),
                        message: format!("competitor '{preset}' failed to start: {error}"),
                    });
                }
            }
        }
        let submissions: Vec<String> = entries
            .iter()
            .enumerate()
            .map(|(index, (preset, child))| {
                format!("[{}] preset {preset}:\n{}", index + 1, child.answer.trim())
            })
            .collect();
        let judge = run
            .spawn_worker(
                &format!(
                    "Score every submission from 0 to 10 on goal fit and evidence. Answer with \
                     one JSON object: {{\"scores\": [{{\"entry\": <number>, \"score\": <0-10>, \
                     \"reason\": \"<why>\"}}], \"winner\": <number>}}. There are {} entries.",
                    entries.len()
                ),
                &run.base_context(&submissions.join("\n\n")),
                Some(&run.preset_or("judge_preset", JUDGE_PRESET)),
            )
            .await?;
        let scoreboard = control_json(&judge, "judge")?;
        let winner = scoreboard
            .get("winner")
            .and_then(Value::as_u64)
            .map(|value| value.saturating_sub(1) as usize)
            .unwrap_or(0)
            .min(entries.len().saturating_sub(1));
        let (preset, child) = &entries[winner];
        let mut result = ChildResult::simple(run.run_id(), child.answer.clone());
        result.structured = Some(serde_json::json!({
            "winner_preset": preset,
            "scoreboard": scoreboard,
        }));
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "arena",
                "competitors": competitors,
                "winner": winner + 1,
            }),
        );
        Ok(result)
    }
}

/// Handoff chain: each child may transfer to the next specialist; the chain
/// ends at the first child that answers without a transfer.
pub struct HandoffChain;

#[async_trait]
impl WorkflowPattern for HandoffChain {
    fn name(&self) -> &str {
        "handoff"
    }

    fn describe(&self) -> String {
        "Children may transfer to the next specialist; the chain ends at the first final answer."
            .into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let max_hops = run.param_usize("max_hops", 4);
        let mut hops = 0;
        let mut current_goal = run.ctx.request.goal.clone();
        let mut chain: Vec<String> = Vec::new();
        let mut last: Option<ChildResult> = None;
        while hops < max_hops {
            if run.ctx.cancelled() {
                return Err(SubagentError::Cancelled(run.run_id().to_string()));
            }
            let reply = run
                .spawn_worker(
                    &current_goal,
                    &run.base_context(&format!(
                        "Handoff hop {} of {max_hops}. If another specialist must take over, \
                         answer with one JSON object: {{\\\"transfer_to\\\": \\\"<preset>\\\", \
                         \\\"goal\\\": \\\"<the refined goal for them>\\\"}}. Otherwise answer \
                         normally and completely.",
                        hops + 1
                    )),
                    None,
                )
                .await?;
            let transfer = extract_json(&reply.answer).and_then(|value| {
                value
                    .get("transfer_to")
                    .and_then(Value::as_str)
                    .map(|preset| {
                        (
                            preset.to_string(),
                            value
                                .get("goal")
                                .and_then(Value::as_str)
                                .unwrap_or(&current_goal)
                                .to_string(),
                        )
                    })
            });
            match transfer {
                Some((preset, next_goal)) => {
                    chain.push(format!("hop {}: transferred to {preset}", hops + 1));
                    current_goal = next_goal;
                    let _ = preset;
                    hops += 1;
                }
                None => {
                    chain.push(format!("hop {}: final answer", hops + 1));
                    last = Some(reply);
                    break;
                }
            }
        }
        let reply = last.ok_or_else(|| SubagentError::ExecutionFailed {
            run_id: run.run_id().to_string(),
            message: format!("the handoff chain never produced a final answer in {max_hops} hops"),
        })?;
        let mut result = ChildResult::simple(run.run_id(), reply.answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "handoff",
                "hops": hops + 1,
                "chain": chain,
            }),
        );
        Ok(result)
    }
}

/// Blackboard: contributors read and append to one shared state; a moderator
/// child ends the session when the state answers the goal.
pub struct Blackboard;

#[async_trait]
impl WorkflowPattern for Blackboard {
    fn name(&self) -> &str {
        "blackboard"
    }

    fn describe(&self) -> String {
        "Contributors append to one shared state each round; a moderator closes it.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let contributors = run.param_usize("contributors", 2);
        let max_rounds = run.param_usize("max_rounds", 3);
        let mut board = run.ctx.request.context.clone();
        let mut rounds_used = 0;
        let mut done = false;
        'outer: for round in 1..=max_rounds {
            rounds_used = round;
            for contributor in 0..contributors {
                if run.ctx.cancelled() {
                    return Err(SubagentError::Cancelled(run.run_id().to_string()));
                }
                let reply = run
                    .spawn_worker(
                        &format!(
                            "Contribute to the shared board for: {} (contributor {} of \
                             {contributors}, round {round})",
                            run.ctx.request.goal,
                            contributor + 1
                        ),
                        &run.base_context(&format!(
                            "Shared board:\n{}",
                            if board.trim().is_empty() {
                                "(empty)"
                            } else {
                                board.trim()
                            }
                        )),
                        None,
                    )
                    .await?;
                if !board.trim().is_empty() {
                    board.push_str("\n");
                }
                board.push_str(reply.answer.trim());
            }
            let moderator = run
                .spawn_worker(
                    &format!(
                        "Does the board answer the goal completely? Answer with one JSON object: \
                         {{\\\"done\\\": true|false, \\\"missing\\\": \\\"<gaps, if any>\\\"}}"
                    ),
                    &run.base_context(&format!(
                        "Goal: {}\nBoard:\n{}",
                        run.ctx.request.goal, board
                    )),
                    Some(&run.preset_or("moderator_preset", JUDGE_PRESET)),
                )
                .await?;
            if let Some(verdict) = extract_json(&moderator.answer) {
                if verdict
                    .get("done")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    done = true;
                    break 'outer;
                }
            }
        }
        let mut result = ChildResult::simple(run.run_id(), board);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "blackboard",
                "rounds": rounds_used,
                "complete": done,
            }),
        );
        Ok(result)
    }
}

/// Reflexion: a draft, a self-critique, a refined answer — one pass by default.
pub struct Reflexion;

#[async_trait]
impl WorkflowPattern for Reflexion {
    fn name(&self) -> &str {
        "reflexion"
    }

    fn describe(&self) -> String {
        "Draft, critique, refine — the single-worker loop with an inner critic.".into()
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let passes = run.param_usize("passes", 1).max(1);
        let mut answer = run
            .spawn_worker(&run.ctx.request.goal, &run.base_context(""), None)
            .await?
            .answer;
        for pass in 1..=passes {
            let critique = run
                .spawn_worker(
                    &format!("Critique this answer and list concrete fixes"),
                    &run.base_context(&format!(
                        "Goal: {}\nAnswer:\n{}",
                        run.ctx.request.goal,
                        answer.trim()
                    )),
                    Some(&run.preset_or("critic_preset", JUDGE_PRESET)),
                )
                .await?;
            let refined = run
                .spawn_worker(
                    &run.ctx.request.goal,
                    &run.base_context(&format!(
                        "Refinement pass {pass}. Apply this critique:\n{}",
                        critique.answer.trim()
                    )),
                    None,
                )
                .await?;
            answer = refined.answer;
        }
        let mut result = ChildResult::simple(run.run_id(), answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "reflexion",
                "passes": passes,
            }),
        );
        Ok(result)
    }
}

/// DAG workflow: named nodes with dependencies; ready nodes run concurrently
/// and every child sees its dependencies' answers.
pub struct DagWorkflow;

#[derive(Debug, Clone, serde::Deserialize)]
struct DagNode {
    id: String,
    goal: String,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
}

#[async_trait]
impl WorkflowPattern for DagWorkflow {
    fn name(&self) -> &str {
        "dag"
    }

    fn describe(&self) -> String {
        "A dependency graph of nodes; ready nodes run concurrently with their inputs.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, run: WorkflowRun<'_>) -> SubagentResult<ChildResult> {
        let nodes: Vec<DagNode> = run
            .param_value("nodes")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value(item.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        if nodes.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the dag workflow requires a 'nodes' array parameter".into(),
            ));
        }
        let mut by_id: BTreeMap<String, DagNode> = BTreeMap::new();
        for node in nodes {
            if by_id.insert(node.id.clone(), node).is_some() {
                return Err(SubagentError::InvalidRequest(format!(
                    "the dag has a duplicate node id"
                )));
            }
        }
        for node in by_id.values() {
            for dep in &node.depends_on {
                if !by_id.contains_key(dep) {
                    return Err(SubagentError::InvalidRequest(format!(
                        "node '{}' depends on unknown node '{}'",
                        node.id, dep
                    )));
                }
            }
        }

        let mut outputs: BTreeMap<String, String> = BTreeMap::new();
        let mut completed: Vec<String> = Vec::new();
        let total = by_id.len();
        while completed.len() < total {
            if run.ctx.cancelled() {
                return Err(SubagentError::Cancelled(run.run_id().to_string()));
            }
            let ready: Vec<DagNode> = by_id
                .values()
                .filter(|node| {
                    !completed.contains(&node.id)
                        && node.depends_on.iter().all(|dep| completed.contains(dep))
                })
                .cloned()
                .collect();
            if ready.is_empty() {
                return Err(SubagentError::InvalidRequest(
                    "the dag has a dependency cycle".into(),
                ));
            }
            let mut futures = Vec::with_capacity(ready.len());
            for node in &ready {
                let inputs: Vec<String> = node
                    .depends_on
                    .iter()
                    .filter_map(|dep| outputs.get(dep).map(|answer| format!("[{dep}] {answer}")))
                    .collect();
                let context = run.base_context(&format!(
                    "Inputs from earlier nodes:\n{}",
                    if inputs.is_empty() {
                        "(none)".into()
                    } else {
                        inputs.join("\n\n")
                    }
                ));
                let preset = node.preset.clone();
                let goal = node.goal.clone();
                futures.push(
                    async move { run.spawn_worker(&goal, &context, preset.as_deref()).await },
                );
            }
            let results = futures_util::future::join_all(futures).await;
            for (node, outcome) in ready.iter().zip(results) {
                match outcome {
                    Ok(child) => {
                        outputs.insert(node.id.clone(), child.answer.trim().to_string());
                    }
                    Err(error) => {
                        return Err(SubagentError::ExecutionFailed {
                            run_id: run.run_id().to_string(),
                            message: format!("dag node '{}' failed: {error}", node.id),
                        });
                    }
                }
                completed.push(node.id.clone());
            }
        }
        // The sink: the last-completed node's output is the workflow answer.
        let last_id = completed.last().cloned().unwrap_or_default();
        let answer = outputs.get(&last_id).cloned().unwrap_or_default();
        let mut result = ChildResult::simple(run.run_id(), answer);
        run.report(
            &mut result,
            serde_json::json!({
                "pattern": "dag",
                "nodes": total,
                "order": completed,
            }),
        );
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// Registry + the `workflow` strategy
// ---------------------------------------------------------------------------

/// Every built-in pattern, in registry order.
pub fn builtin_patterns() -> Vec<Box<dyn WorkflowPattern>> {
    vec![
        Box::new(SequentialPipeline),
        Box::new(ParallelFanOut),
        Box::new(MapReduce),
        Box::new(RouterPattern),
        Box::new(OrchestratorWorkers),
        Box::new(EvaluatorOptimizer),
        Box::new(PlanExecute),
        Box::new(HierarchicalTeams),
        Box::new(Debate),
        Box::new(Voting),
        Box::new(Arena),
        Box::new(HandoffChain),
        Box::new(Blackboard),
        Box::new(Reflexion),
        Box::new(DagWorkflow),
    ]
}

/// A registry with every built-in pattern installed.
pub fn workflow_registry() -> Arc<WorkflowRegistry> {
    let registry: WorkflowRegistry = TypedRegistry::new("workflow");
    for pattern in builtin_patterns() {
        registry.register(Arc::from(pattern));
    }
    Arc::new(registry)
}

/// The `workflow` strategy: one strategy name that dispatches to the pattern
/// registry. Spawn with `strategy = "workflow"` and `parameters.workflow =
/// "<pattern>"`; the pattern's knobs ride the same parameter map.
pub struct WorkflowStrategy {
    registry: Arc<WorkflowRegistry>,
}

impl WorkflowStrategy {
    /// The strategy over one pattern registry.
    pub fn new(registry: Arc<WorkflowRegistry>) -> Self {
        Self { registry }
    }

    /// The strategy over the built-in patterns.
    pub fn with_builtins() -> Self {
        Self::new(workflow_registry())
    }

    /// The pattern registry, so operators can extend it.
    pub fn registry(&self) -> &Arc<WorkflowRegistry> {
        &self.registry
    }
}

#[async_trait]
impl DelegationStrategy for WorkflowStrategy {
    fn name(&self) -> &str {
        "workflow"
    }

    fn describe(&self) -> String {
        format!(
            "Runs a named multi-agent workflow pattern; {} patterns registered.",
            self.registry.len()
        )
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult> {
        let pattern_name = ctx
            .request
            .parameters
            .get("workflow")
            .and_then(Value::as_str)
            .unwrap_or("orchestrator")
            .to_string();
        let pattern = self.registry.require(&pattern_name)?;
        let run = WorkflowRun { gate, ctx: &ctx };
        let mut result = pattern.run(run).await?;
        // Clamp through the budget like every strategy's answer.
        let (clamped, truncated) = ctx.budget.clamp_summary(&result.answer);
        result.answer = clamped;
        result.truncated = truncated;
        result.group = ctx.request.group.clone();
        Ok(result)
    }
}

/// The pattern names a runtime with built-ins always has.
pub fn builtin_pattern_names() -> Vec<String> {
    builtin_patterns()
        .into_iter()
        .map(|pattern| pattern.name().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// A gate whose children answer from a scripted list, in spawn order.
    struct ScriptedGate {
        replies: Mutex<VecDeque<String>>,
    }

    #[async_trait]
    impl SpawnGate for ScriptedGate {
        async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
            Ok(ChildResult::simple(&ctx.run_id, "executor work"))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<ChildResult> {
            let mut replies = self.replies.lock().unwrap();
            let answer = replies
                .pop_front()
                .unwrap_or_else(|| format!("(no script for: {})", request.goal));
            Ok(ChildResult::simple(&RunId::new(), answer))
        }
    }

    fn context(goal: &str, parameters: Vec<(&str, Value)>) -> ChildContext {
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

    fn scripted(replies: &[&str]) -> ScriptedGate {
        ScriptedGate {
            replies: Mutex::new(replies.iter().map(|reply| reply.to_string()).collect()),
        }
    }

    #[test]
    fn json_extraction_tolerates_prose_and_fences() {
        assert_eq!(
            extract_json("The answer:\n```json\n{\"a\": 1}\n```").unwrap()["a"],
            1
        );
        assert_eq!(
            extract_json("prefix {\"b\": {\"c\": 2}} suffix").unwrap()["b"]["c"],
            2
        );
        assert!(extract_json("no json here").is_none());
    }

    #[tokio::test]
    async fn the_registry_holds_every_built_in_pattern() {
        let registry = workflow_registry();
        assert_eq!(registry.len(), 15);
        for name in [
            "sequential",
            "parallel",
            "map_reduce",
            "router",
            "orchestrator",
            "evaluator_optimizer",
            "plan_execute",
            "hierarchical",
            "debate",
            "voting",
            "arena",
            "handoff",
            "blackboard",
            "reflexion",
            "dag",
        ] {
            assert!(registry.get(name).is_some(), "{name} must be registered");
        }
        assert_eq!(builtin_pattern_names().len(), 15);
    }

    #[tokio::test]
    async fn the_orchestrator_decomposes_runs_and_synthesizes() {
        let gate = scripted(&[
            "{\"subtasks\": [{\"goal\": \"a\"}, {\"goal\": \"b\"}]}",
            "worker a result",
            "worker b result",
            "final synthesis",
        ]);
        let pattern = OrchestratorWorkers;
        let result = pattern
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context("build the thing", vec![]),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "final synthesis");
        let report = result.route_report.unwrap();
        assert_eq!(report["pattern"], "orchestrator");
        assert_eq!(report["subtasks"], 2);
        assert_eq!(report["failures"], 0);
    }

    #[tokio::test]
    async fn the_evaluator_loop_stops_on_pass_and_reports_rounds() {
        let gate = scripted(&[
            "draft one",
            "{\"pass\": false, \"feedback\": \"add tests\"}",
            "draft two with tests",
            "{\"pass\": true, \"feedback\": \"\"}",
        ]);
        let result = EvaluatorOptimizer
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context("ship it", vec![("max_rounds", serde_json::json!(3))]),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "draft two with tests");
        assert_eq!(result.route_report.unwrap()["rounds"], 2);
    }

    #[tokio::test]
    async fn the_arena_scores_every_competitor_and_picks_the_winner() {
        let gate = scripted(&[
            "research answer",
            "planner answer",
            "coder answer",
            "{\"scores\": [{\"entry\": 1, \"score\": 7}, {\"entry\": 3, \"score\": 9}], \"winner\": 3}",
        ]);
        let result = Arena
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context(
                    "solve the puzzle",
                    vec![(
                        "competitors",
                        serde_json::json!(["deep-research", "planner", "coder"]),
                    )],
                ),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "coder answer");
        assert_eq!(
            result.structured.as_ref().unwrap()["winner_preset"],
            "coder"
        );
    }

    #[tokio::test]
    async fn the_router_routes_and_the_worker_answers() {
        let gate = scripted(&[
            "{\"preset\": \"coder\", \"reason\": \"it is a code task\"}",
            "the code answer",
        ]);
        let result = RouterPattern
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context("fix the bug", vec![]),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "the code answer");
        let report = result.route_report.unwrap();
        assert_eq!(report["routed_to"], "coder");
    }

    #[tokio::test]
    async fn the_dag_runs_ready_nodes_and_feeds_dependencies() {
        let gate = scripted(&["base answer", "derived from base answer"]);
        let result = DagWorkflow
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context(
                    "run the graph",
                    vec![(
                        "nodes",
                        serde_json::json!([
                            {"id": "base", "goal": "do the base"},
                            {"id": "next", "goal": "do the next", "depends_on": ["base"]}
                        ]),
                    )],
                ),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "derived from base answer");
        assert_eq!(result.route_report.unwrap()["nodes"], 2);
    }

    #[tokio::test]
    async fn a_dag_cycle_is_refused_and_a_sequential_pipeline_chains() {
        let error = DagWorkflow
            .run(WorkflowRun {
                gate: &scripted(&[]),
                ctx: &context(
                    "cycle",
                    vec![(
                        "nodes",
                        serde_json::json!([
                            {"id": "a", "goal": "x", "depends_on": ["b"]},
                            {"id": "b", "goal": "y", "depends_on": ["a"]}
                        ]),
                    )],
                ),
            })
            .await
            .expect_err("a cycle is refused");
        assert!(error.to_string().contains("cycle"), "{error}");

        let gate = scripted(&["stage one", "stage two"]);
        let result = SequentialPipeline
            .run(WorkflowRun {
                gate: &gate,
                ctx: &context(
                    "chain",
                    vec![("stages", serde_json::json!(["polish", "summarize"]))],
                ),
            })
            .await
            .unwrap();
        assert_eq!(result.answer, "stage two");
    }

    #[tokio::test]
    async fn the_workflow_strategy_dispatches_by_name() {
        let strategy = WorkflowStrategy::with_builtins();
        assert_eq!(strategy.name(), "workflow");
        assert_eq!(strategy.registry().len(), 15);

        let gate = scripted(&[
            "{\"subtasks\": [{\"goal\": \"only one\"}]}",
            "worker result",
            "synthesized",
        ]);
        let mut ctx = context(
            "dynamic",
            vec![("workflow", serde_json::json!("orchestrator"))],
        );
        ctx.request.strategy = Some("workflow".into());
        let result = strategy.run(&gate, ctx).await.unwrap();
        assert_eq!(result.answer, "synthesized");
    }
}
