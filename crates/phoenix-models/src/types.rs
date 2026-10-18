//! Provider-independent request/response types.
//!
//! These types are deliberately close to the intersection of the major provider APIs rather than
//! to any single vendor, so that adding an adapter never changes the agent loop.

use phoenix_core::{FinishReason, Message, Result as PResult, ToolCall, ToolSpec, Usage};
use serde::{Deserialize, Serialize};

/// How the model should spend reasoning effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Minimal,
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReasoningEffort::Minimal => "minimal",
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "minimal" => ReasoningEffort::Minimal,
            "low" => ReasoningEffort::Low,
            "medium" => ReasoningEffort::Medium,
            "high" => ReasoningEffort::High,
            _ => return None,
        })
    }
}

/// Tool selection policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Tool(String),
}

/// Structured output request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResponseFormat {
    Text,
    JsonObject,
    JsonSchema {
        schema: serde_json::Value,
        name: String,
    },
}

/// A normalized chat completion request.
#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    /// Upstream model name (already resolved through the model registry).
    pub model: String,
    pub messages: Vec<Message>,
    #[allow(clippy::type_complexity)]
    pub tools: Vec<ToolSpec>,
    pub tool_choice: Option<ToolChoice>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub stop: Vec<String>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub response_format: Option<ResponseFormat>,
    pub stream: bool,
    /// Free-form provider parameters forwarded verbatim (never guessed, only configured).
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            ..Default::default()
        }
    }

    pub fn with_tools(mut self, tools: Vec<ToolSpec>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    pub fn streaming(mut self) -> Self {
        self.stream = true;
        self
    }
}

/// A normalized chat completion response.
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub reasoning_content: Option<String>,
    pub finish_reason: FinishReason,
    pub usage: Usage,
    pub model: String,
    pub latency_ms: u64,
    /// Raw provider finish/stop string, retained for diagnostics.
    pub raw_finish: Option<String>,
}

impl ChatResponse {
    pub fn is_tool_call(&self) -> bool {
        !self.tool_calls.is_empty()
    }
}

/// Streaming delta.
#[derive(Debug, Clone, Default)]
pub struct ChatChunk {
    pub delta_text: String,
    pub delta_reasoning: String,
    /// Accumulated tool-call delta. `index` identifies the call across chunks.
    pub tool_call_index: Option<usize>,
    pub tool_call_id: Option<String>,
    pub tool_call_name: Option<String>,
    pub tool_call_arguments_delta: Option<String>,
    pub finish_reason: Option<FinishReason>,
    pub raw_finish: Option<String>,
    /// Usage is typically emitted in the final chunk (requires `stream_options.include_usage`).
    pub usage: Option<Usage>,
}

/// A model discovered from a provider's endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamModel {
    pub id: String,
    #[serde(default)]
    pub owned_by: Option<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    /// Capabilities are only populated when the provider publishes them; otherwise every flag
    /// stays `NotVerified` and the UI must say so.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Type of a boxed streaming response.
pub type ChatStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = PResult<ChatChunk>> + Send + 'static>>;
