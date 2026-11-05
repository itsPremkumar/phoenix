//! The executor port: how a spawned child actually does its work.
//!
//! Phoenix's agent loop (`phoenix-agent`) is the real executor: it runs the
//! tool-calling loop, the worktree isolation, the heartbeat and the resume
//! machinery. This crate deliberately does **not** depend on it — it defines the
//! port the agent loop implements, so the subagent platform stays reusable from
//! tests, tools and future executors without dragging the whole agent stack in.
//!
//! The port is reusable, but the standard Phoenix CLI does not currently mount
//! a `SubagentRuntime` backed by `AgentRunner`. Phoenix's existing child-run
//! path remains in `phoenix-agent`; an application adapter must explicitly map
//! its profile, thread, run, cancellation, budget and storage contracts before
//! supplying a [`ClosureExecutor`]. Do not wire a placeholder executor into a
//! production host. Everything else in this crate — budgets, state, events,
//! verification, recovery and close — works identically over a real executor.

use async_trait::async_trait;
use futures_util::future::BoxFuture;

use crate::error::SubagentResult;
use crate::spawn::ChildContext;
use crate::ChildResult;

/// The port one child execution implements. The runtime calls `execute` exactly
/// once per attempt, after the run is authorized and the record is persisted;
/// the implementation runs the work, honours `ctx.cancelled()` between steps,
/// reports through `ctx.progress`, and returns the final result or the failure.
#[async_trait]
pub trait SubagentExecutor: Send + Sync {
    async fn execute(&self, ctx: ChildContext) -> SubagentResult<ChildResult>;

    /// The executor's stable short name, for inventory and diagnostics.
    fn executor_name(&self) -> &str {
        "executor"
    }
}

/// An executor built from an async closure — an application composition can
/// adapt its agent loop without adding a dependency edge to this crate.
pub struct ClosureExecutor<F>
where
    F: Fn(ChildContext) -> BoxFuture<'static, SubagentResult<ChildResult>> + Send + Sync,
{
    function: F,
    name: String,
}

impl<F> ClosureExecutor<F>
where
    F: Fn(ChildContext) -> BoxFuture<'static, SubagentResult<ChildResult>> + Send + Sync,
{
    /// An executor named for diagnostics.
    pub fn new(name: impl Into<String>, function: F) -> Self {
        Self {
            function,
            name: name.into(),
        }
    }
}

#[async_trait]
impl<F> SubagentExecutor for ClosureExecutor<F>
where
    F: Fn(ChildContext) -> BoxFuture<'static, SubagentResult<ChildResult>> + Send + Sync,
{
    async fn execute(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
        (self.function)(ctx).await
    }

    fn executor_name(&self) -> &str {
        &self.name
    }
}

/// The boxed-future alias the closure executor takes.
pub type ExecutorFuture = BoxFuture<'static, SubagentResult<ChildResult>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::events::{EventSink, InMemoryEventSink};
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, SpawnRequest};
    use std::sync::Arc;
    use std::time::Duration;

    fn context() -> ChildContext {
        let run_id = phoenix_core::RunId::new();
        ChildContext {
            run_id: run_id.clone(),
            request: SpawnRequest::new("test goal"),
            spec: crate::spawn::ResolvedSpec {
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

    #[tokio::test]
    async fn a_closure_executor_runs_and_reports_its_name() {
        let executor = ClosureExecutor::new("test", |ctx: ChildContext| {
            Box::pin(async move { Ok(ChildResult::simple(&ctx.run_id, "done")) })
        });
        assert_eq!(executor.executor_name(), "test");
        let result = executor.execute(context()).await.unwrap();
        assert_eq!(result.answer, "done");
    }

    #[tokio::test]
    async fn the_executor_sees_cancellation_and_progress() {
        let sink = Arc::new(InMemoryEventSink::new(64));
        let run_id = phoenix_core::RunId::new();
        let mut ctx = context();
        ctx.progress = ProgressReporter::new(run_id.to_string(), sink.clone());
        ctx.cancel.cancel();

        let executor = ClosureExecutor::new("checking", |ctx: ChildContext| {
            Box::pin(async move {
                ctx.progress.note("saw the flag").await;
                if ctx.cancelled() {
                    return Err(crate::error::SubagentError::Cancelled(
                        ctx.run_id.to_string(),
                    ));
                }
                Ok(ChildResult::simple(&ctx.run_id, "unreachable"))
            })
        });
        let error = executor.execute(ctx).await.expect_err("cancelled");
        assert!(error.to_string().contains("was cancelled"), "{error}");

        tokio::time::sleep(Duration::from_millis(10)).await;
        let journal = sink.list(&run_id.to_string()).await.unwrap();
        assert!(journal.iter().any(|entry| entry.event.kind() == "progress"));
    }
}
