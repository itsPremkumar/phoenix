//! Model client abstraction: the harness core is model-free; this module
//! provides the trait, a `phoenix-models` adapter, and a scripted test client.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use phoenix_core::{Message as CoreMessage, Role, ToolCall, ToolSpec};
use phoenix_durable_core::doc::ModelRef;
use phoenix_durable_core::Ctx;
use serde::{Deserialize, Serialize};

/// One tool definition offered to the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// A normalized generation request (provider-agnostic).
#[derive(Debug, Clone)]
pub struct GenerateRequest {
    /// Which model to use; None = host default.
    pub model: Option<ModelRef>,
    pub messages: Vec<CoreMessage>,
    pub tools: Vec<ToolDef>,
    /// Per-conversation UUIDv7 session identity — forwarded for provider
    /// prompt-cache affinity; survives reopen/retry/reset/compaction.
    pub session_id: String,
    pub max_tokens: Option<u32>,
    pub thinking_level: Option<String>,
}

/// Final outcome of one generation.
#[derive(Debug, Clone)]
pub struct ModelOutcome {
    pub content: String,
    pub tool_calls: Vec<ToolCallRecord>,
    pub usage: Option<(u64, u64)>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// Streams via `progress` (message_update chunks), resolves with the final
/// outcome. Implementations must honor `ctx.cancel`.
#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn generate(
        &self,
        request: GenerateRequest,
        progress: &(dyn Fn(String) + Send + Sync),
        ctx: &Ctx,
    ) -> Result<ModelOutcome, String>;
}

/// Scripted client for golden-run tests: no live model, deterministic.
#[derive(Default)]
pub struct ScriptedModelClient {
    steps: Mutex<VecDeque<ScriptedStep>>,
}

#[derive(Debug, Clone)]
pub struct ScriptedStep {
    pub content: String,
    pub tool_calls: Vec<ScriptedToolCall>,
}

#[derive(Debug, Clone)]
pub struct ScriptedToolCall {
    pub name: String,
    pub arguments: serde_json::Value,
}

impl ScriptedModelClient {
    pub fn new(steps: Vec<ScriptedStep>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
        }
    }

    pub fn push(&self, step: ScriptedStep) {
        self.steps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(step);
    }
}

#[async_trait]
impl ModelClient for ScriptedModelClient {
    async fn generate(
        &self,
        _request: GenerateRequest,
        progress: &(dyn Fn(String) + Send + Sync),
        _ctx: &Ctx,
    ) -> Result<ModelOutcome, String> {
        let step = self
            .steps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .ok_or_else(|| "scripted model exhausted".to_string())?;
        progress(step.content.clone());
        Ok(ModelOutcome {
            content: step.content,
            tool_calls: step
                .tool_calls
                .into_iter()
                .map(|c| ToolCallRecord {
                    id: format!("call_{}", phoenix_durable_core::new_id()),
                    name: c.name,
                    arguments: c.arguments,
                })
                .collect(),
            usage: Some((10, 5)),
            model: Some("scripted".into()),
        })
    }
}

/// Adapter over the existing `phoenix-models` router.
pub struct PhoenixModelsClient {
    router: Arc<phoenix_models::ModelRouter>,
    default_model: String,
}

impl PhoenixModelsClient {
    pub fn new(
        router: Arc<phoenix_models::ModelRouter>,
        default_model: impl Into<String>,
    ) -> Self {
        Self {
            router,
            default_model: default_model.into(),
        }
    }

    /// Adapter with no host-default model: requests must name a model (or the
    /// conversation's `px.agent` must) or generation fails with a clear error.
    pub fn from_router(router: Arc<phoenix_models::ModelRouter>) -> Self {
        Self {
            router,
            default_model: String::new(),
        }
    }
}

#[async_trait]
impl ModelClient for PhoenixModelsClient {
    async fn generate(
        &self,
        request: GenerateRequest,
        progress: &(dyn Fn(String) + Send + Sync),
        ctx: &Ctx,
    ) -> Result<ModelOutcome, String> {
        let model = request
            .model
            .as_ref()
            .map(|m| m.model_id.clone())
            .unwrap_or_else(|| self.default_model.clone());
        if model.is_empty() {
            return Err(
                "no model configured: set `model` in the conversation's px.agent or a default \
                 model in the Phoenix model config"
                    .into(),
            );
        }

        let mut chat = phoenix_models::ChatRequest::new(model, request.messages.clone())
            .with_tools(
                request
                    .tools
                    .iter()
                    .map(|t| {
                        ToolSpec::new(
                            t.name.clone(),
                            t.description.clone(),
                            t.parameters.clone(),
                            phoenix_core::RiskLevel::ReadOnly,
                        )
                    })
                    .collect(),
            )
            .streaming();
        if let Some(max) = request.max_tokens {
            chat = chat.with_max_tokens(max);
        }
        chat.extra
            .insert("session_id".into(), serde_json::json!(request.session_id));

        let mut stream = self
            .router
            .stream(chat)
            .await
            .map_err(|e| format!("model stream failed: {e}"))?;

        let mut text = String::new();
        let mut calls: Vec<ToolCall> = Vec::new();
        let mut usage: Option<(u64, u64)> = None;
        loop {
            let chunk = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err("generation cancelled".into()),
                item = futures_util::StreamExt::next(&mut stream) => item,
            };
            let Some(item) = chunk else { break };
            let chunk = item.map_err(|e| format!("model chunk failed: {e}"))?;
            if !chunk.delta_text.is_empty() {
                text.push_str(&chunk.delta_text);
                progress(chunk.delta_text.clone());
            }
            if let Some(index) = chunk.tool_call_index {
                while calls.len() <= index {
                    calls.push(ToolCall::new("", serde_json::json!({})));
                }
                let call = &mut calls[index];
                if let Some(name) = &chunk.tool_call_name {
                    call.name.push_str(name);
                }
                if let Some(delta) = &chunk.tool_call_arguments_delta {
                    // Arguments arrive as a JSON string delta.
                    let mut raw = serde_json::to_string(&call.arguments)
                        .unwrap_or_else(|_| "{}".into());
                    if raw == "{}" || raw.is_empty() {
                        raw = String::new();
                    }
                    raw.push_str(delta);
                    call.arguments = serde_json::from_str(&raw)
                        .unwrap_or(serde_json::json!({}));
                }
                if let Some(id) = &chunk.tool_call_id {
                    call.id = id.clone();
                }
            }
            if let Some(u) = &chunk.usage {
                usage = Some((u.input_tokens, u.output_tokens));
            }
        }

        Ok(ModelOutcome {
            content: text,
            tool_calls: calls
                .into_iter()
                .filter(|c| !c.name.is_empty())
                .map(|c| ToolCallRecord {
                    id: c.id,
                    name: c.name,
                    arguments: c.arguments,
                })
                .collect(),
            usage,
            model: None,
        })
    }
}

/// Helper: build a user message for prompt assembly.
pub fn user_message(text: impl Into<String>) -> CoreMessage {
    CoreMessage::new(Role::User, text)
}
