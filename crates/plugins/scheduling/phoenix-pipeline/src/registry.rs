use async_trait::async_trait;

use phoenix_core::Result;

use crate::context::{HookOutcome, ModelCallCtx, ToolCallCtx, TurnCtx};

#[async_trait]
pub trait ModelHook: Send + Sync {
    fn name(&self) -> &str;

    async fn on_model_call(&self, ctx: &mut ModelCallCtx<'_>) -> Result<HookOutcome>;
}

#[async_trait]
pub trait ToolHook: Send + Sync {
    fn name(&self) -> &str;

    async fn on_tool_call(&self, ctx: &mut ToolCallCtx<'_>) -> Result<HookOutcome>;
}

#[async_trait]
pub trait LifecycleHook: Send + Sync {
    fn name(&self) -> &str;

    async fn on_turn_start(&self, _ctx: &mut TurnCtx) -> Result<()> {
        Ok(())
    }

    async fn on_turn_end(&self, _ctx: &mut TurnCtx) -> Result<()> {
        Ok(())
    }
}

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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_model(&mut self, hook: std::sync::Arc<dyn ModelHook>) -> &mut Self {
        self.model.push(hook);
        self
    }

    pub fn push_tool(&mut self, hook: std::sync::Arc<dyn ToolHook>) -> &mut Self {
        self.tool.push(hook);
        self
    }

    pub fn push_lifecycle(&mut self, hook: std::sync::Arc<dyn LifecycleHook>) -> &mut Self {
        self.lifecycle.push(hook);
        self
    }

    pub fn model_names(&self) -> Vec<&str> {
        self.model.iter().map(|hook| hook.name()).collect()
    }

    pub fn tool_names(&self) -> Vec<&str> {
        self.tool.iter().map(|hook| hook.name()).collect()
    }

    pub fn lifecycle_names(&self) -> Vec<&str> {
        self.lifecycle.iter().map(|hook| hook.name()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.model.is_empty() && self.tool.is_empty() && self.lifecycle.is_empty()
    }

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

    pub async fn run_turn_start(&self, ctx: &mut TurnCtx) -> Result<()> {
        for hook in &self.lifecycle {
            if let Err(error) = hook.on_turn_start(ctx).await {
                tracing::warn!(hook = hook.name(), %error, "lifecycle hook failed at turn start");
            }
        }
        Ok(())
    }

    pub async fn run_turn_end(&self, ctx: &mut TurnCtx) -> Result<()> {
        for hook in &self.lifecycle {
            if let Err(error) = hook.on_turn_end(ctx).await {
                tracing::warn!(hook = hook.name(), %error, "lifecycle hook failed at turn end");
            }
        }
        Ok(())
    }
}
