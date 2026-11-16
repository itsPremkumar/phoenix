use async_trait::async_trait;
use futures_util::future::BoxFuture;

use crate::error::SubagentResult;
use crate::spawn::ChildContext;
use crate::ChildResult;

#[async_trait]
pub trait SubagentExecutor: Send + Sync {
    async fn execute(&self, ctx: ChildContext) -> SubagentResult<ChildResult>;

    fn executor_name(&self) -> &str {
        "executor"
    }
}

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
