//! Delegation strategies: how one spawn turns into work.
//!
//! The platform document names four execution strategies:
//!
//! - **delegate** — the child runs the goal and its result returns to the parent.
//! - **transfer** — a handoff: the child takes over the goal and its outcome is
//!   the parent's, reported as a transfer so the parent's transcript shows the
//!   handoff rather than a duplicate run.
//! - **spawn** — an independent child run the parent collects later; the
//!   built-in composes `subgoals` before returning.
//! - **batch** — fan-out over several tasks with a bounded concurrency.
//!
//! A strategy runs *inside* the spawned child's task. The runtime hands it a
//! [`SpawnGate`] — the narrow surface it may use to run its own work
//! ([`SpawnGate::run_executor`]) and compose further children
//! ([`SpawnGate::spawn_child`]) — plus the child's [`ChildContext`]. The gate is
//! a trait so a strategy never sees the runtime's concrete type, which breaks
//! the composition cycle.
//!
//! Strategies are registered in the same typed registry discipline as presets
//! and roles, so third parties can contribute `swarm`, `goal_dag` or their own —
//! the built-ins here are the platform floor, not the ceiling.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{SubagentError, SubagentResult};
use crate::registry::Named;
use crate::spawn::{ChildContext, SpawnRequest};
use crate::ChildResult;

/// The narrow surface a strategy uses to run work and compose children. The
/// runtime implements it; the strategy never sees the concrete runtime type.
#[async_trait]
pub trait SpawnGate: Send + Sync {
    /// Run the executor for this child — the strategy's own work.
    async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult>;

    /// Spawn one child under the caller's lineage and budget, run it to a
    /// result, and return the result.
    async fn spawn_child(
        &self,
        parent: &ChildContext,
        request: SpawnRequest,
    ) -> SubagentResult<ChildResult>;

    /// Spawn several children under the same parent concurrently.
    /// Refusals are per-child: a refused child becomes that slot's error and
    /// its siblings still run — the per-task refusal invariant. Results retain
    /// request order even when children finish in a different order. The
    /// runtime gate applies the platform-wide concurrency limit.
    async fn spawn_children(
        &self,
        parent: &ChildContext,
        requests: Vec<SpawnRequest>,
    ) -> Vec<SubagentResult<ChildResult>> {
        futures_util::future::join_all(
            requests
                .into_iter()
                .map(|request| self.spawn_child(parent, request)),
        )
        .await
    }
}

/// The strategy port.
#[async_trait]
pub trait DelegationStrategy: Send + Sync {
    /// Run the strategy for one child. The returned result is what the parent
    /// collects for this run.
    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult>;

    /// The strategy's stable short name (registry key).
    fn name(&self) -> &str;

    /// One user-facing line for pickers; never sent to the model.
    fn describe(&self) -> String {
        String::new()
    }

    /// Whether the strategy composes children of its own (inventory metadata).
    fn composes_children(&self) -> bool {
        false
    }
}

impl Named for Box<dyn DelegationStrategy> {
    fn name(&self) -> &str {
        // Deref explicitly: `self.name()` would recurse into this same method
        // through the Box's own Named impl.
        (**self).name()
    }
}

/// The strategy descriptor a spawn request may name, for callers that want the
/// built-ins without registry lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyKind {
    Delegate,
    Transfer,
    Spawn,
    Batch,
}

impl StrategyKind {
    /// The registry name of the strategy kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            StrategyKind::Delegate => "delegate",
            StrategyKind::Transfer => "transfer",
            StrategyKind::Spawn => "spawn",
            StrategyKind::Batch => "batch",
        }
    }
}

/// The built-in `delegate`: run the goal as given and return the result to the
/// parent. The summary is whatever the executor produced; the runtime's budget
/// clamp has already been applied to the context, and the result carries the
/// route report the executor resolved.
pub struct DelegateStrategy;

#[async_trait]
impl DelegationStrategy for DelegateStrategy {
    fn name(&self) -> &str {
        "delegate"
    }

    fn describe(&self) -> String {
        "The child runs the goal and its result returns to the parent.".into()
    }

    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult> {
        gate.run_executor(ctx).await
    }
}

/// The built-in `transfer`: the child takes the goal over and the parent's
/// outcome is the child's outcome. The report names the handoff so the
/// parent's transcript shows the transfer, not a duplicate run.
pub struct TransferStrategy;

#[async_trait]
impl DelegationStrategy for TransferStrategy {
    fn name(&self) -> &str {
        "transfer"
    }

    fn describe(&self) -> String {
        "The child takes the goal over; the parent's outcome is the child's.".into()
    }

    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult> {
        let mut result = gate.run_executor(ctx).await?;
        result.route_report = Some(merge_report(
            result.route_report,
            serde_json::json!({ "strategy": "transfer", "transferred": true }),
        ));
        Ok(result)
    }
}

/// The built-in `spawn`: the child composes independent children through the
/// gate before returning. The default composition is one sub-goal per value in
/// the request's `subgoals` parameter; a request without `subgoals` runs the
/// executor directly. Composition failures are per-sub-goal: one refused or
/// failed sub-goal is reported, its siblings still run.
pub struct SpawnStrategy;

#[async_trait]
impl DelegationStrategy for SpawnStrategy {
    fn name(&self) -> &str {
        "spawn"
    }

    fn describe(&self) -> String {
        "The child composes independent sub-agent runs and collects their results.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult> {
        let subgoals: Vec<String> = match ctx.request.parameters.get("subgoals") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        };
        if subgoals.is_empty() {
            return gate.run_executor(ctx).await;
        }

        let requests: Vec<SpawnRequest> = subgoals
            .iter()
            .map(|goal| {
                let mut request = SpawnRequest::new(goal.clone());
                request.owner = ctx.request.owner.clone();
                request.toolsets = ctx.request.toolsets.clone();
                request
            })
            .collect();
        let children = gate.spawn_children(&ctx, requests).await;
        let mut report = String::new();
        let mut failures = 0;
        for (goal, outcome) in subgoals.iter().zip(children) {
            match outcome {
                Ok(child) => report.push_str(&format!("- {goal}: {}\n", child.answer.trim())),
                Err(error) => {
                    failures += 1;
                    report.push_str(&format!("- {goal}: failed ({error})\n"));
                }
            }
        }
        if failures == subgoals.len() {
            return Err(SubagentError::ExecutionFailed {
                run_id: ctx.run_id.to_string(),
                message: "every composed sub-goal failed".into(),
            });
        }
        let mut result = ChildResult::simple(&ctx.run_id, report);
        result.route_report = Some(serde_json::json!({
            "strategy": "spawn",
            "subgoals": subgoals.len(),
            "failures": failures,
        }));
        Ok(result)
    }
}

/// The built-in `batch`: the request's `tasks` array fans out over the gate
/// with a per-request concurrency bound. Each task is a full spawn; one refused
/// or failed task is that slot's error, its siblings still run. The batch
/// refuses outright only when *every* task failed — then there is no result to
/// return.
pub struct BatchStrategy;

#[async_trait]
impl DelegationStrategy for BatchStrategy {
    fn name(&self) -> &str {
        "batch"
    }

    fn describe(&self) -> String {
        "The request fans out over bounded concurrent tasks; per-task refusals fail alone.".into()
    }

    fn composes_children(&self) -> bool {
        true
    }

    async fn run(&self, gate: &dyn SpawnGate, ctx: ChildContext) -> SubagentResult<ChildResult> {
        let tasks: Vec<Value> = match ctx.request.parameters.get("tasks") {
            Some(Value::Array(items)) => items.clone(),
            _ => {
                return Err(SubagentError::InvalidRequest(
                    "the batch strategy requires a 'tasks' array parameter".into(),
                ))
            }
        };
        if tasks.is_empty() {
            return Err(SubagentError::InvalidRequest(
                "the batch strategy received an empty 'tasks' array".into(),
            ));
        }

        let concurrency = ctx
            .request
            .parameters
            .get("concurrency")
            .and_then(Value::as_u64)
            .map(|value| value.max(1) as usize)
            .unwrap_or(4);
        let requests: Vec<SpawnRequest> = tasks
            .iter()
            .map(|task| {
                let goal = task
                    .get("goal")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let mut request = SpawnRequest::new(goal)
                    .with_context(
                        task.get("context")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    )
                    .in_group(
                        ctx.request
                            .group
                            .clone()
                            .unwrap_or_else(|| "batch".into()),
                    );
                request.owner = ctx.request.owner.clone();
                request.toolsets = ctx.request.toolsets.clone();
                if let Some(preset) = task.get("preset").and_then(Value::as_str) {
                    request = request.as_preset(preset);
                }
                request
            })
            .collect();

        let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(concurrency));
        // Borrowed futures joined in place: the gate reference stays inside
        // this method's lifetime, and the semaphore bounds how many children
        // run at once.
        let mut futures = Vec::with_capacity(requests.len());
        for request in requests {
            let bounded = BoundedGate {
                gate,
                semaphore: semaphore.clone(),
            };
            let parent = ChildContext {
                run_id: ctx.run_id.clone(),
                request: ctx.request.clone(),
                spec: ctx.spec.clone(),
                budget: ctx.budget.clone(),
                lineage: ctx.lineage.clone(),
                cancel: ctx.cancel.shared(),
                progress: ctx.progress.clone(),
            };
            futures.push(async move { bounded.spawn_child(&parent, request).await });
        }
        let outcomes = futures_util::future::join_all(futures).await;
        let mut lines = Vec::with_capacity(outcomes.len());
        let mut failures = 0;
        for (index, outcome) in outcomes.into_iter().enumerate() {
            match outcome {
                Ok(child) => lines.push(format!(
                    "task {}: {}\n{}",
                    index,
                    child.run_id,
                    child.answer.trim()
                )),
                Err(error) => {
                    failures += 1;
                    lines.push(format!("task {index}: refused or failed ({error})"));
                }
            }
        }
        if failures == lines.len() {
            return Err(SubagentError::ExecutionFailed {
                run_id: ctx.run_id.to_string(),
                message: "every batch task failed; no result to return".into(),
            });
        }
        let mut result = ChildResult::simple(&ctx.run_id, lines.join("\n"));
        result.route_report = Some(serde_json::json!({
            "strategy": "batch",
            "tasks": lines.len(),
            "failures": failures,
            "concurrency": concurrency,
        }));
        Ok(result)
    }
}

/// A gate wrapper that bounds one batch's fan-out with a semaphore.
struct BoundedGate<'a> {
    gate: &'a dyn SpawnGate,
    semaphore: std::sync::Arc<tokio::sync::Semaphore>,
}

#[async_trait]
impl SpawnGate for BoundedGate<'_> {
    async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
        self.gate.run_executor(ctx).await
    }

    async fn spawn_child(
        &self,
        parent: &ChildContext,
        request: SpawnRequest,
    ) -> SubagentResult<ChildResult> {
        let _permit = self
            .semaphore
            .acquire()
            .await
            .map_err(|_| SubagentError::Closing("the batch's semaphore closed".into()))?;
        self.gate.spawn_child(parent, request).await
    }
}

/// Merge a strategy's report fields into an existing route report without
/// losing what the executor put there.
fn merge_report(existing: Option<Value>, extra: Value) -> Value {
    match existing {
        Some(mut report) => {
            if let (Some(object), Some(extra_object)) =
                (report.as_object_mut(), extra.as_object())
            {
                for (key, value) in extra_object {
                    object.insert(key.clone(), value.clone());
                }
            }
            report
        }
        None => extra,
    }
}

/// A strategy test double: named, no behavior.
#[cfg(test)]
pub struct TestOnlyStrategy {
    pub name: &'static str,
}

#[cfg(test)]
#[async_trait]
impl DelegationStrategy for TestOnlyStrategy {
    fn name(&self) -> &str {
        self.name
    }

    async fn run(&self, _gate: &dyn SpawnGate, _ctx: ChildContext) -> SubagentResult<ChildResult> {
        Err(SubagentError::Other("test-only strategy cannot run".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::sync::Arc;
    use std::sync::Mutex;

    /// A gate that answers composed children from a scripted list.
    struct FakeGate {
        answers: Vec<String>,
        calls: Mutex<usize>,
    }

    #[async_trait]
    impl SpawnGate for FakeGate {
        async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
            Ok(ChildResult::simple(&ctx.run_id, "executor work done"))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<ChildResult> {
            let mut calls = self.calls.lock().unwrap();
            let index = *calls;
            *calls += 1;
            drop(calls);
            let answer = self
                .answers
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("done: {}", request.goal));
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
                Arc::new(InMemoryEventSink::new(64)),
            ),
        }
    }

    #[test]
    fn strategy_kinds_map_to_registry_names() {
        assert_eq!(StrategyKind::Delegate.as_str(), "delegate");
        assert_eq!(StrategyKind::Transfer.as_str(), "transfer");
        assert_eq!(StrategyKind::Spawn.as_str(), "spawn");
        assert_eq!(StrategyKind::Batch.as_str(), "batch");
    }

    #[tokio::test]
    async fn delegate_runs_the_executor_and_transfer_reports_the_handoff() {
        let gate = FakeGate {
            answers: vec![],
            calls: Mutex::new(0),
        };
        let result = DelegateStrategy
            .run(&gate, context("the goal", vec![]))
            .await
            .unwrap();
        assert_eq!(result.answer, "executor work done");

        let result = TransferStrategy
            .run(&gate, context("the goal", vec![]))
            .await
            .unwrap();
        let report = result.route_report.unwrap();
        assert_eq!(report["strategy"], "transfer");
        assert_eq!(report["transferred"], true);
    }

    #[tokio::test]
    async fn spawn_composes_children_and_reports_failures_alone() {
        let gate = FakeGate {
            answers: vec!["first done".into()],
            calls: Mutex::new(0),
        };
        let outcome = SpawnStrategy
            .run(
                &gate,
                context(
                    "compose",
                    vec![("subgoals", serde_json::json!(["goal one", "goal two"]))],
                ),
            )
            .await
            .unwrap();
        assert!(outcome.answer.contains("goal one: first done"));
        assert!(outcome.answer.contains("goal two: done: goal two"));
        let report = outcome.route_report.unwrap();
        assert_eq!(report["subgoals"], 2);
        assert_eq!(report["failures"], 0);
    }

    #[tokio::test]
    async fn spawn_children_runs_concurrently_and_keeps_request_order() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct ConcurrentGate {
            active: AtomicUsize,
            maximum: AtomicUsize,
        }

        #[async_trait]
        impl SpawnGate for ConcurrentGate {
            async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
                Ok(ChildResult::simple(&ctx.run_id, "unused"))
            }

            async fn spawn_child(
                &self,
                _parent: &ChildContext,
                request: SpawnRequest,
            ) -> SubagentResult<ChildResult> {
                let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                self.maximum.fetch_max(active, Ordering::SeqCst);
                // Different completion times prove the result vector is restored to request
                // order rather than completion order.
                let delay = match request.goal.as_str() {
                    "first" => 30,
                    "second" => 15,
                    _ => 1,
                };
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                self.active.fetch_sub(1, Ordering::SeqCst);
                Ok(ChildResult::simple(&RunId::new(), request.goal))
            }
        }

        let gate = ConcurrentGate {
            active: AtomicUsize::new(0),
            maximum: AtomicUsize::new(0),
        };
        let outcomes = gate
            .spawn_children(
                &context("parent", vec![]),
                vec![
                    SpawnRequest::new("first"),
                    SpawnRequest::new("second"),
                    SpawnRequest::new("third"),
                ],
            )
            .await;

        assert!(gate.maximum.load(Ordering::SeqCst) > 1);
        let answers: Vec<String> = outcomes
            .into_iter()
            .map(|outcome| outcome.expect("each child succeeds").answer)
            .collect();
        assert_eq!(
            answers,
            vec!["first".to_string(), "second".to_string(), "third".to_string()]
        );
    }

    #[tokio::test]
    async fn spawn_without_subgoals_takes_the_executor_path() {
        let gate = FakeGate {
            answers: vec![],
            calls: Mutex::new(0),
        };
        let result = SpawnStrategy.run(&gate, context("plain", vec![])).await.unwrap();
        assert_eq!(result.answer, "executor work done");
    }

    #[tokio::test]
    async fn batch_requires_tasks_and_fans_out_with_a_bound() {
        let gate = FakeGate {
            answers: vec![],
            calls: Mutex::new(0),
        };
        let error = BatchStrategy
            .run(&gate, context("batch", vec![]))
            .await
            .expect_err("no tasks array");
        assert!(error.to_string().contains("'tasks' array"), "{error}");

        let error = BatchStrategy
            .run(&gate, context("batch", vec![("tasks", serde_json::json!([]))]))
            .await
            .expect_err("empty tasks");
        assert!(error.to_string().contains("empty 'tasks'"), "{error}");

        let result = BatchStrategy
            .run(
                &gate,
                context(
                    "batch",
                    vec![
                        (
                            "tasks",
                            serde_json::json!([{"goal": "a"}, {"goal": "b"}, {"goal": "c"}]),
                        ),
                        ("concurrency", serde_json::json!(2)),
                    ],
                ),
            )
            .await
            .unwrap();
        assert!(result.answer.contains("task 0"));
        assert!(result.answer.contains("task 2"));
        let report = result.route_report.unwrap();
        assert_eq!(report["tasks"], 3);
        assert_eq!(report["concurrency"], 2);
    }

    #[tokio::test]
    async fn batch_refuses_only_when_every_task_failed() {
        struct RefusingGate;
        #[async_trait]
        impl SpawnGate for RefusingGate {
            async fn run_executor(&self, _ctx: ChildContext) -> SubagentResult<ChildResult> {
                Err(SubagentError::Other("unused".into()))
            }
            async fn spawn_child(
                &self,
                _parent: &ChildContext,
                _request: SpawnRequest,
            ) -> SubagentResult<ChildResult> {
                Err(SubagentError::BudgetExceeded("no room".into()))
            }
        }
        let error = BatchStrategy
            .run(
                &RefusingGate,
                context("batch", vec![("tasks", serde_json::json!([{"goal": "a"}]))]),
            )
            .await
            .expect_err("every task failed");
        assert!(
            error.to_string().contains("every batch task failed"),
            "{error}"
        );
    }
}
