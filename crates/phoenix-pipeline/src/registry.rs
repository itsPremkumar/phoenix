//! The hook traits and the pipeline that runs them.
//!
//! The contract is deliberately small. A hook is named, it receives a context, and it returns
//! an outcome. There is no ordering magic: hooks run in registration order, and the
//! registration order is the operator's policy.

use async_trait::async_trait;

use phoenix_core::Result;

use crate::context::{HookOutcome, ModelCallCtx, ToolCallCtx, TurnCtx};

/// A hook that runs before a provider call.
#[async_trait]
pub trait ModelHook: Send + Sync {
    /// A stable name, used in audit records and in the pipeline listing.
    fn name(&self) -> &str;

    /// Inspect or modify the call.
    async fn on_model_call(&self, ctx: &mut ModelCallCtx<'_>) -> Result<HookOutcome>;
}

/// A hook that runs around a tool call.
#[async_trait]
pub trait ToolHook: Send + Sync {
    /// A stable name, used in audit records and in the pipeline listing.
    fn name(&self) -> &str;

    /// Inspect or modify the call.
    async fn on_tool_call(&self, ctx: &mut ToolCallCtx<'_>) -> Result<HookOutcome>;
}

/// A hook that runs around a turn.
#[async_trait]
pub trait LifecycleHook: Send + Sync {
    /// A stable name, used in audit records and in the pipeline listing.
    fn name(&self) -> &str;

    /// Called before the turn starts.
    async fn on_turn_start(&self, _ctx: &mut TurnCtx) -> Result<()> {
        Ok(())
    }

    /// Called after the turn ends, whether it succeeded or failed.
    async fn on_turn_end(&self, _ctx: &mut TurnCtx) -> Result<()> {
        Ok(())
    }
}

/// The ordered set of hooks attached to a runtime.
#[derive(Clone, Default)]
pub struct HookPipeline {
    model: Vec<std::sync::Arc<dyn ModelHook>>,
    tool: Vec<std::sync::Arc<dyn ToolHook>>,
    lifecycle: Vec<std::sync::Arc<dyn LifecycleHook>>,
}

impl std::fmt::Debug for HookPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookPipeline")
            .field("model", &self.model_names())
            .field("tool", &self.tool_names())
            .field("lifecycle", &self.lifecycle_names())
            .finish()
    }
}

impl HookPipeline {
    /// An empty pipeline.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a model hook.
    pub fn push_model(&mut self, hook: std::sync::Arc<dyn ModelHook>) -> &mut Self {
        self.model.push(hook);
        self
    }

    /// Append a tool hook.
    pub fn push_tool(&mut self, hook: std::sync::Arc<dyn ToolHook>) -> &mut Self {
        self.tool.push(hook);
        self
    }

    /// Append a lifecycle hook.
    pub fn push_lifecycle(&mut self, hook: std::sync::Arc<dyn LifecycleHook>) -> &mut Self {
        self.lifecycle.push(hook);
        self
    }

    /// The names of the registered model hooks, in order.
    pub fn model_names(&self) -> Vec<&str> {
        self.model.iter().map(|hook| hook.name()).collect()
    }

    /// The names of the registered tool hooks, in order.
    pub fn tool_names(&self) -> Vec<&str> {
        self.tool.iter().map(|hook| hook.name()).collect()
    }

    /// The names of the registered lifecycle hooks, in order.
    pub fn lifecycle_names(&self) -> Vec<&str> {
        self.lifecycle.iter().map(|hook| hook.name()).collect()
    }

    /// Whether the pipeline has no hooks at all.
    pub fn is_empty(&self) -> bool {
        self.model.is_empty() && self.tool.is_empty() && self.lifecycle.is_empty()
    }

    /// Run the model hooks in order.
    ///
    /// The first hook that vetoes wins: the remaining hooks do not run, and the veto reason is
    /// returned. A hook that fails does not stop the pipeline — the failure is logged and the
    /// call proceeds, because a broken extension must not take the runtime down.
    pub async fn run_model_hooks(&self, ctx: &mut ModelCallCtx<'_>) -> HookOutcome {
        for hook in &self.model {
            match hook.on_model_call(ctx).await {
                Ok(outcome) => {
                    if let Some(reason) = outcome.veto_reason() {
                        tracing::warn!(hook = hook.name(), reason, "model hook vetoed the call");
                        return HookOutcome::Veto {
                            reason: reason.to_string(),
                        };
                    }
                }
                Err(error) => {
                    tracing::warn!(hook = hook.name(), %error, "model hook failed; continuing");
                }
            }
        }
        HookOutcome::Continue
    }

    /// Run the tool hooks in order.
    ///
    /// The first hook that vetoes wins. A hook that fails is logged and the call proceeds.
    pub async fn run_tool_hooks(&self, ctx: &mut ToolCallCtx<'_>) -> HookOutcome {
        for hook in &self.tool {
            match hook.on_tool_call(ctx).await {
                Ok(outcome) => {
                    if let Some(reason) = outcome.veto_reason() {
                        tracing::warn!(hook = hook.name(), reason, "tool hook vetoed the call");
                        return HookOutcome::Veto {
                            reason: reason.to_string(),
                        };
                    }
                }
                Err(error) => {
                    tracing::warn!(hook = hook.name(), %error, "tool hook failed; continuing");
                }
            }
        }
        HookOutcome::Continue
    }

    /// Run the turn-start hooks.
    pub async fn run_turn_start(&self, ctx: &mut TurnCtx) -> Result<()> {
        for hook in &self.lifecycle {
            if let Err(error) = hook.on_turn_start(ctx).await {
                tracing::warn!(hook = hook.name(), %error, "lifecycle hook failed at turn start");
            }
        }
        Ok(())
    }

    /// Run the turn-end hooks.
    pub async fn run_turn_end(&self, ctx: &mut TurnCtx) -> Result<()> {
        for hook in &self.lifecycle {
            if let Err(error) = hook.on_turn_end(ctx).await {
                tracing::warn!(hook = hook.name(), %error, "lifecycle hook failed at turn end");
            }
        }
        Ok(())
    }
}
