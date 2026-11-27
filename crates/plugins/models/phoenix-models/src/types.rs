use phoenix_core::{FinishReason, Message, Result as PResult, ToolCall, ToolSpec, Usage};
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Tool(String),
}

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

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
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

#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub reasoning_content: Option<String>,
    pub finish_reason: FinishReason,
    /// `None` means the provider did not report usage. It must never be
    /// flattened into `Usage::default()`: zero tokens/zero cost is a claim,
    /// not an observation (AL-05).
    pub usage: Option<Usage>,
    pub model: String,
    pub latency_ms: u64,
    pub raw_finish: Option<String>,
}

impl ChatResponse {
    pub fn is_tool_call(&self) -> bool {
        !self.tool_calls.is_empty()
    }

    /// True only when the provider actually reported a usage chunk/object.
    pub fn usage_reported(&self) -> bool {
        self.usage.is_some()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatChunk {
    pub delta_text: String,
    pub delta_reasoning: String,
    pub tool_call_index: Option<usize>,
    pub tool_call_id: Option<String>,
    pub tool_call_name: Option<String>,
    pub tool_call_arguments_delta: Option<String>,
    pub finish_reason: Option<FinishReason>,
    pub raw_finish: Option<String>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpstreamModel {
    pub id: String,
    #[serde(default)]
    pub owned_by: Option<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

pub type ChatStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = PResult<ChatChunk>> + Send + 'static>>;

#[cfg(test)]
mod tests {
    use super::*;

    /// AL-05 regression: a response assembled from a stream with no usage
    /// chunk keeps `usage = None`; it must never become `Usage::default()`.
    #[test]
    fn a_stream_without_a_usage_chunk_is_unknown_not_zero() {
        let response = ChatResponse {
            content: "answer".into(),
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: FinishReason::Stop,
            usage: None,
            model: "model".into(),
            latency_ms: 0,
            raw_finish: None,
        };
        assert_eq!(response.usage, None);
        assert!(!response.usage_reported());

        let measured = ChatResponse {
            usage: Some(Usage {
                input_tokens: 7,
                output_tokens: 3,
                ..Default::default()
            }),
            ..response
        };
        assert!(measured.usage_reported());
        assert_eq!(measured.usage.unwrap().total_tokens(), 10);
    }
}
