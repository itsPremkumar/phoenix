//! The hook pipeline for the Phoenix agent runtime.
//!
//! This crate is Phoenix's replacement for Alpha's LangChain middleware stack. It defines a
//! small contract — a named hook, a context it may inspect and mutate, an outcome — and the
//! built-in behaviours that Alpha implements as middleware.
//!
//! It is deliberately free of HTTP, SQL and provider knowledge, so it can be reasoned about
//! and tested on its own. The agent runtime owns the pipeline; a hook never grants a tool, a
//! permission or a capability.

pub mod context;
pub mod hooks;
pub mod registry;

pub use context::{HookOutcome, ModelCallCtx, ToolCallCtx, TurnCtx, TURN_ABORTED_MARKER};
pub use hooks::{
    apply_output_budget, strip_control_characters, CircuitBreakerHook, ContextWindowHook,
    InputSanitizationHook, LoopDetectionHook, MemoryContextHook, ReadBeforeWriteHook,
    SkillIndexHook, TokenBudgetHook, ToolOutputBudgetHook, TrajectoryEntry, TrajectoryHook,
    TurnAbortGuardHook,
};
pub use registry::{HookPipeline, LifecycleHook, ModelHook, ToolHook};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::TURN_ABORTED_MARKER;
    use async_trait::async_trait;
    use phoenix_core::{Message, Role, ToolCall, ToolSpec};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingModelHook {
        calls: Arc<AtomicUsize>,
        veto: bool,
    }

    #[async_trait]
    impl ModelHook for CountingModelHook {
        fn name(&self) -> &str {
            "counting"
        }

        async fn on_model_call(
            &self,
            _ctx: &mut ModelCallCtx<'_>,
        ) -> phoenix_core::Result<HookOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.veto {
                Ok(HookOutcome::Veto {
                    reason: "refused".into(),
                })
            } else {
                Ok(HookOutcome::Continue)
            }
        }
    }

    struct FailingModelHook;

    #[async_trait]
    impl ModelHook for FailingModelHook {
        fn name(&self) -> &str {
            "failing"
        }

        async fn on_model_call(
            &self,
            _ctx: &mut ModelCallCtx<'_>,
        ) -> phoenix_core::Result<HookOutcome> {
            Err(phoenix_core::PhoenixError::Internal("boom".into()))
        }
    }

    fn message(text: &str) -> Message {
        Message::new(Role::User, text)
    }

    #[tokio::test]
    async fn a_model_hook_runs_exactly_once_per_call() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut pipeline = HookPipeline::new();
        pipeline.push_model(Arc::new(CountingModelHook {
            calls: calls.clone(),
            veto: false,
        }));

        let mut messages = vec![message("hi")];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = pipeline.run_model_hooks(&mut ctx).await;
        assert!(outcome.is_continue());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_first_veto_wins_and_stops_the_remaining_hooks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut pipeline = HookPipeline::new();
        pipeline.push_model(Arc::new(CountingModelHook {
            calls: calls.clone(),
            veto: true,
        }));
        pipeline.push_model(Arc::new(CountingModelHook {
            calls: calls.clone(),
            veto: false,
        }));

        let mut messages = vec![message("hi")];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = pipeline.run_model_hooks(&mut ctx).await;
        assert_eq!(outcome.veto_reason(), Some("refused"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failing_hook_does_not_stop_the_pipeline() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut pipeline = HookPipeline::new();
        pipeline.push_model(Arc::new(FailingModelHook));
        pipeline.push_model(Arc::new(CountingModelHook {
            calls: calls.clone(),
            veto: false,
        }));

        let mut messages = vec![message("hi")];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = pipeline.run_model_hooks(&mut ctx).await;
        assert!(outcome.is_continue());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn hook_order_is_registration_order() {
        let mut pipeline = HookPipeline::new();
        pipeline.push_model(Arc::new(CountingModelHook {
            calls: Arc::new(AtomicUsize::new(0)),
            veto: false,
        }));
        pipeline.push_tool(Arc::new(LoopDetectionHook::new(2)));
        assert_eq!(pipeline.model_names(), vec!["counting"]);
        assert_eq!(pipeline.tool_names(), vec!["loop_detection"]);
        assert!(!pipeline.is_empty());
    }

    #[tokio::test]
    async fn the_abort_marker_is_exported_for_the_runtime() {
        assert_eq!(TURN_ABORTED_MARKER, "<turn_aborted>");
    }
}
