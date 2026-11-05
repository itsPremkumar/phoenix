//! LLM abstraction (`swarms/utils/litellm_wrapper.py` port).
//!
//! The orchestration layer never talks to a provider directly — it depends on the
//! [`SwarmLlm`] trait. Production wires [`ModelRouterLlm`] (Phoenix's `ModelRouter`,
//! feature `router`); tests wire [`ScriptedLlm`]. Structured outputs are obtained
//! through OpenAI-style function calling via [`request_json`], exactly like swarms.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::types::{ChatTurn, UsageSnapshot};

/// Function-calling tool schema as an OpenAI-style JSON object
/// (`{"type": "function", "function": {"name", "description", "parameters"}}`).
pub type ToolSchema = Value;

/// One tool call produced by the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// A chat-completion request in swarms-native shape.
#[derive(Debug, Clone, Default)]
pub struct LlmRequest {
    pub model: String,
    pub messages: Vec<ChatTurn>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub top_p: Option<f32>,
    /// OpenAI-style tool schemas offered to the model.
    pub tools: Vec<ToolSchema>,
    /// `auto` | `required` | `none` | `{"name": "<tool>"}`.
    pub tool_choice: Option<String>,
    /// Stop sequences (the stopping token).
    pub stop: Vec<String>,
    /// JSON-Schema structured output request (used when the provider prefers
    /// response_format over tool calls).
    pub json_schema: Option<(String, Value)>,
    /// `minimal` | `low` | `medium` | `high`.
    pub reasoning_effort: Option<String>,
}

impl LlmRequest {
    pub fn new(model: impl Into<String>, messages: Vec<ChatTurn>) -> Self {
        Self {
            model: model.into(),
            messages,
            ..Default::default()
        }
    }

    pub fn with_temperature(mut self, t: f32) -> Self {
        self.temperature = Some(t);
        self
    }

    pub fn with_max_tokens(mut self, t: u32) -> Self {
        self.max_tokens = Some(t);
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolSchema>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_tool_choice(mut self, choice: &str) -> Self {
        self.tool_choice = Some(choice.to_owned());
        self
    }

    pub fn with_stop(mut self, stop: Vec<String>) -> Self {
        self.stop = stop;
        self
    }

    pub fn with_json_schema(mut self, name: &str, schema: Value) -> Self {
        self.json_schema = Some((name.to_owned(), schema));
        self
    }
}

/// A chat-completion response.
#[derive(Debug, Clone, Default)]
pub struct LlmResponse {
    pub content: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub usage: UsageSnapshot,
    pub finish_reason: String,
    pub model: String,
}

impl LlmResponse {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            finish_reason: "stop".to_owned(),
            ..Default::default()
        }
    }

    pub fn is_tool_call(&self) -> bool {
        !self.tool_calls.is_empty()
    }
}

/// Streaming callback receiving each text delta.
pub type StreamCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// The LLM abstraction every agent and structure executes through.
#[async_trait]
pub trait SwarmLlm: Send + Sync + std::fmt::Debug {
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse>;

    /// Streaming completion. Default implementation ignores the callback and
    /// delegates to [`SwarmLlm::complete`]; adapters with true streaming override it.
    async fn stream(&self, request: &LlmRequest, _on_chunk: StreamCallback) -> Result<LlmResponse> {
        self.complete(request).await
    }
}

/// Request a structured JSON object by forcing a single function call, falling
/// back to JSON-in-content parsing (with one self-repair retry feeding the parse
/// error back to the model) — the swarms `_generate_structured_output` behavior.
pub async fn request_json(
    llm: &dyn SwarmLlm,
    request: &LlmRequest,
    schema_name: &str,
    schema: Value,
) -> Result<Value> {
    let mut attempt = request.clone();
    let mut last_err: Option<SwarmsError> = None;
    for round in 0..2 {
        if round == 1 {
            // Self-repair round: replay the conversation plus the parse error.
            let repair = format!(
                "The previous response was invalid: {}. Respond again with a single valid JSON object that strictly matches the schema.",
                last_err.as_ref().map(|e| e.to_string()).unwrap_or_default()
            );
            attempt.messages.push(ChatTurn::assistant(
                last_err
                    .as_ref()
                    .map(|_| "<invalid response>".to_owned())
                    .unwrap_or_default(),
            ));
            attempt.messages.push(ChatTurn::user(repair));
        }
        attempt.tools = vec![crate::swarms::tools::function_schema(
            schema_name,
            "Respond with a JSON object matching the required schema.",
            schema.clone(),
        )];
        attempt.tool_choice = Some("required".to_owned());
        let response = llm.complete(&attempt).await?;
        if let Some(call) = response.tool_calls.first() {
            if let Value::Object(_) = call.arguments {
                return Ok(call.arguments.clone());
            }
            last_err = Some(SwarmsError::Parse(format!(
                "tool arguments were not an object: {}",
                call.arguments
            )));
            continue;
        }
        if response.content.trim().is_empty() {
            last_err = Some(SwarmsError::Parse("empty response".into()));
            continue;
        }
        match extract_json(&response.content) {
            Ok(v) => return Ok(v),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| SwarmsError::Parse("structured output failed".into())))
}

/// Extract a JSON object from model content, tolerating code fences and prose.
pub fn extract_json(content: &str) -> Result<Value> {
    let trimmed = content.trim();
    // Strip ```json ... ``` fences.
    let without_fences = if trimmed.starts_with("```") {
        let inner = trimmed
            .trim_start_matches("```json")
            .trim_start_matches("```");
        inner.trim_end_matches("```").trim()
    } else {
        trimmed
    };
    if let Ok(v) = serde_json::from_str::<Value>(without_fences) {
        return Ok(v);
    }
    // Fall back to the first balanced {...} block.
    let bytes: Vec<char> = without_fences.chars().collect();
    for start in 0..bytes.len() {
        if bytes[start] != '{' {
            continue;
        }
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for end in start..bytes.len() {
            let c = bytes[end];
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '\\' if in_string => escaped = true,
                '"' => in_string = !in_string,
                '{' if !in_string => depth += 1,
                '}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        let candidate: String = bytes[start..=end].iter().collect();
                        if let Ok(v) = serde_json::from_str::<Value>(&candidate) {
                            return Ok(v);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    Err(SwarmsError::Parse(format!(
        "no JSON object found in: {}",
        content.chars().take(200).collect::<String>()
    )))
}

// ---------------------------------------------------------------------------
// Scripted LLM (tests)
// ---------------------------------------------------------------------------

/// Deterministic LLM for tests: yields scripted responses in order, repeating the
/// last one when exhausted. Entries may be plain text or a tool-call marker
/// `{"__tool__": {"name": ..., "arguments": ...}}`.
#[derive(Debug, Default)]
pub struct ScriptedLlm {
    responses: parking_lot::Mutex<Vec<LlmResponse>>,
    pub calls: parking_lot::Mutex<Vec<LlmRequest>>,
}

impl ScriptedLlm {
    pub fn new(responses: Vec<LlmResponse>) -> Self {
        Self {
            responses: parking_lot::Mutex::new(responses),
            calls: parking_lot::Mutex::new(Vec::new()),
        }
    }

    pub fn from_texts(texts: Vec<&str>) -> Self {
        Self::new(texts.into_iter().map(LlmResponse::text).collect())
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().len()
    }
}

#[async_trait]
impl SwarmLlm for ScriptedLlm {
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse> {
        self.calls.lock().push(request.clone());
        let mut responses = self.responses.lock();
        let response = if responses.len() > 1 {
            responses.remove(0)
        } else {
            responses
                .first()
                .cloned()
                .unwrap_or_else(|| LlmResponse::text(""))
        };
        Ok(response)
    }
}

// ---------------------------------------------------------------------------
// ModelRouter adapter (feature "router")
// ---------------------------------------------------------------------------

#[cfg(feature = "router")]
mod router_adapter {
    use super::*;
    use async_trait::async_trait;
    use phoenix_core::message::Message;
    use phoenix_core::model::Usage;
    use phoenix_core::tool::ToolSpec;
    use phoenix_models::router::ModelRouter;
    use phoenix_models::types::{ChatRequest, ChatResponse, ResponseFormat, ToolChoice};

    /// Executes swarms requests through Phoenix's `ModelRouter` (provider registry,
    /// fallback routing, usage tracking). Model names are passed through verbatim.
    #[derive(Clone)]
    pub struct ModelRouterLlm {
        router: ModelRouter,
    }

    impl std::fmt::Debug for ModelRouterLlm {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ModelRouterLlm").finish()
        }
    }

    impl ModelRouterLlm {
        pub fn new(router: ModelRouter) -> Self {
            Self { router }
        }

        fn to_chat_request(&self, request: &LlmRequest, stream: bool) -> ChatRequest {
            let mut messages: Vec<Message> = Vec::with_capacity(request.messages.len());
            for turn in &request.messages {
                match turn.role {
                    crate::swarms::types::TurnRole::System => {
                        messages.push(Message::system(turn.content.clone()));
                    }
                    crate::swarms::types::TurnRole::User => {
                        messages.push(Message::user(turn.content.clone()));
                    }
                    crate::swarms::types::TurnRole::Assistant => match &turn.tool_calls {
                        Some(calls) if !calls.is_empty() => {
                            let converted: Vec<phoenix_core::message::ToolCall> = calls
                                .iter()
                                .map(|c| {
                                    phoenix_core::message::ToolCall::new(
                                        c.name.clone(),
                                        c.arguments.clone(),
                                    )
                                })
                                .collect();
                            messages.push(Message::assistant_tool_calls(
                                converted,
                                turn.content.clone(),
                            ));
                        }
                        _ => messages.push(Message::assistant(turn.content.clone())),
                    },
                    crate::swarms::types::TurnRole::Tool => {
                        messages.push(Message::tool_result(
                            turn.tool_call_id.clone().unwrap_or_default(),
                            turn.tool_name.clone().unwrap_or_default(),
                            turn.content.clone(),
                        ));
                    }
                }
            }
            let mut req = ChatRequest::new(request.model.clone(), messages);
            if !request.tools.is_empty() {
                req.tools = request
                    .tools
                    .iter()
                    .filter_map(schema_to_tool_spec)
                    .collect();
            }
            req.tool_choice = request.tool_choice.as_deref().map(|choice| match choice {
                "auto" => ToolChoice::Auto,
                "required" => ToolChoice::Required,
                "none" => ToolChoice::None,
                name => ToolChoice::Tool(name.trim_matches('"').to_owned()),
            });
            req.max_tokens = request.max_tokens;
            req.temperature = request.temperature;
            req.top_p = request.top_p;
            req.stop = request.stop.clone();
            req.reasoning_effort = request.reasoning_effort.as_deref().map(|e| match e {
                "minimal" => phoenix_models::types::ReasoningEffort::Minimal,
                "low" => phoenix_models::types::ReasoningEffort::Low,
                "high" => phoenix_models::types::ReasoningEffort::High,
                _ => phoenix_models::types::ReasoningEffort::Medium,
            });
            req.response_format =
                request
                    .json_schema
                    .as_ref()
                    .map(|(name, schema)| ResponseFormat::JsonSchema {
                        name: name.clone(),
                        schema: schema.clone(),
                    });
            if stream {
                req = req.streaming();
            }
            req
        }

        fn from_chat_response(response: ChatResponse) -> LlmResponse {
            let usage: &Usage = &response.usage;
            LlmResponse {
                content: response.content,
                tool_calls: response
                    .tool_calls
                    .into_iter()
                    .map(|c| LlmToolCall {
                        id: c.id,
                        name: c.name,
                        arguments: c.arguments,
                    })
                    .collect(),
                usage: UsageSnapshot {
                    input_tokens: usage.input_tokens,
                    output_tokens: usage.output_tokens,
                    total_tokens: usage.total_tokens(),
                    cached_tokens: usage.cached_input_tokens.unwrap_or(0),
                    reasoning_tokens: usage.reasoning_tokens.unwrap_or(0),
                },
                finish_reason: format!("{:?}", response.finish_reason),
                model: response.model,
            }
        }
    }

    /// Convert an OpenAI-style function schema to a Phoenix `ToolSpec`.
    fn schema_to_tool_spec(schema: &Value) -> Option<ToolSpec> {
        let function = schema.get("function").unwrap_or(schema);
        let name = function.get("name")?.as_str()?.to_owned();
        let description = function
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_owned();
        let input_schema = function
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({"type": "object", "properties": {}}));
        Some(ToolSpec::new(
            name,
            description,
            input_schema,
            phoenix_core::tool::RiskLevel::ReadOnly,
        ))
    }

    #[async_trait]
    impl crate::swarms::llm::SwarmLlm for ModelRouterLlm {
        async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse> {
            let req = self.to_chat_request(request, false);
            let response = self
                .router
                .complete(&req)
                .await
                .map_err(|e| SwarmsError::llm(request.model.clone(), e.to_string()))?;
            Ok(Self::from_chat_response(response))
        }

        async fn stream(
            &self,
            request: &LlmRequest,
            on_chunk: crate::swarms::llm::StreamCallback,
        ) -> Result<LlmResponse> {
            let req = self.to_chat_request(request, true);
            let stream = self
                .router
                .stream(req)
                .await
                .map_err(|e| SwarmsError::llm(request.model.clone(), e.to_string()))?;
            use futures_util::StreamExt;
            let mut stream = stream;
            let mut content = String::new();
            let mut usage = UsageSnapshot::default();
            let mut finish_reason = String::new();
            while let Some(chunk) = stream.next().await {
                let chunk =
                    chunk.map_err(|e| SwarmsError::llm(request.model.clone(), e.to_string()))?;
                if !chunk.delta_text.is_empty() {
                    on_chunk(&chunk.delta_text);
                    content.push_str(&chunk.delta_text);
                }
                if let Some(u) = &chunk.usage {
                    usage.input_tokens += u.input_tokens;
                    usage.output_tokens += u.output_tokens;
                    usage.total_tokens += u.total_tokens();
                }
                if let Some(finish) = &chunk.finish_reason {
                    finish_reason = format!("{finish:?}");
                }
            }
            Ok(LlmResponse {
                content,
                tool_calls: Vec::new(),
                usage,
                finish_reason: if finish_reason.is_empty() {
                    "stop".to_owned()
                } else {
                    finish_reason
                },
                model: request.model.clone(),
            })
        }
    }
}

#[cfg(feature = "router")]
pub use router_adapter::ModelRouterLlm;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_handles_fences_and_prose() {
        let v = extract_json("Here you go:\n```json\n{\"a\": 1}\n```").unwrap();
        assert_eq!(v["a"], 1);
        let v = extract_json("prefix {\"b\": {\"c\": 2}} suffix").unwrap();
        assert_eq!(v["b"]["c"], 2);
        assert!(extract_json("no json").is_err());
    }

    #[tokio::test]
    async fn scripted_llm_round_robin() {
        let llm = ScriptedLlm::from_texts(vec!["one", "two"]);
        let r1 = llm.complete(&LlmRequest::new("m", vec![])).await.unwrap();
        let r2 = llm.complete(&LlmRequest::new("m", vec![])).await.unwrap();
        let r3 = llm.complete(&LlmRequest::new("m", vec![])).await.unwrap();
        assert_eq!(r1.content, "one");
        assert_eq!(r2.content, "two");
        // Last response repeats when the script is exhausted.
        assert_eq!(r3.content, "two");
        assert_eq!(llm.call_count(), 3);
    }
}
