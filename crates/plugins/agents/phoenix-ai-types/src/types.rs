use tokio_util::sync::CancellationToken;

pub use phoenix_agent_types::JsNumber;

pub use phoenix_agent_types::ai::{
    AnthropicMessagesCompat, Api, AssistantContentBlock as AssistantContent, AssistantMessage,
    AssistantMessageDiagnostic, AssistantMessageEvent, CacheControlFormat, CacheRetention,
    CompatKind, Context, DataCollection, DiagnosticCode, DiagnosticErrorInfo, DoneStopReason,
    ErrorStopReason, ImageContent, KnownApi, KnownProvider, MaxTokensField, Message, Model,
    ModelCompat, ModelCost, ModelInput, ModelThinkingLevel, NumOrString, OpenAiCompletionsCompat,
    OpenAiResponsesCompat, OpenRouterMaxPrice, OpenRouterRouting, OpenRouterSort,
    OpenRouterThreshold, Provider, ProviderResponse, ServiceTier, StopReason, TextContent,
    TextSignaturePhase, TextSignatureV1, ThinkingBudgets, ThinkingContent, ThinkingFormat,
    ThinkingLevel, ThinkingLevelMap, Tool, ToolCall, ToolResultMessage, Transport, Usage,
    UsageCost, UserContent as UserMessageContent, UserContentBlock as UserOrToolContent,
    UserMessage,
};

pub type JsonSchema = serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum UserBlockPayload<'a> {
    Text(&'a str),
    Image { data: &'a str, mime_type: &'a str },
    Opaque(String),
}

#[must_use]
pub fn user_block_payload(block: &UserOrToolContent) -> UserBlockPayload<'_> {
    if let Some(text) = block.text() {
        return UserBlockPayload::Text(text);
    }
    if let Some((data, mime_type)) = block.image() {
        return UserBlockPayload::Image { data, mime_type };
    }
    let json = match serde_json::to_value(block) {
        Ok(value) => value.to_string(),
        Err(error) => format!("{{\"serialize_error\": {error:?}}}"),
    };
    UserBlockPayload::Opaque(json)
}

pub type OnPayloadHook =
    std::sync::Arc<dyn Fn(serde_json::Value, &Model) -> Option<serde_json::Value> + Send + Sync>;

pub type OnResponseHook = std::sync::Arc<dyn Fn(ProviderResponse, &Model) + Send + Sync>;

#[derive(Clone, Default)]
pub struct StreamOptions {
    pub temperature: Option<f64>,
    pub max_tokens: Option<u64>,
    pub signal: Option<CancellationToken>,
    pub api_key: Option<String>,
    pub transport: Option<Transport>,
    pub service_tier: Option<ServiceTier>,
    pub cache_retention: Option<CacheRetention>,
    pub session_id: Option<String>,
    pub on_payload: Option<OnPayloadHook>,
    pub on_response: Option<OnResponseHook>,
    pub headers: Option<std::collections::HashMap<String, String>>,
    pub timeout_ms: Option<u64>,
    pub metadata: Option<std::collections::HashMap<String, serde_json::Value>>,
}

impl std::fmt::Debug for StreamOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamOptions")
            .field("temperature", &self.temperature)
            .field("max_tokens", &self.max_tokens)
            .field("signal", &self.signal.is_some())
            .field("api_key", &self.api_key.as_ref().map(|_| "<set>"))
            .field("transport", &self.transport)
            .field("service_tier", &self.service_tier)
            .field("cache_retention", &self.cache_retention)
            .field("session_id", &self.session_id)
            .field("on_payload", &self.on_payload.is_some())
            .field("on_response", &self.on_response.is_some())
            .field("headers", &self.headers)
            .field("timeout_ms", &self.timeout_ms)
            .field("metadata", &self.metadata)
            .finish()
    }
}

#[derive(Clone, Default, Debug)]
pub struct SimpleStreamOptions {
    pub base: StreamOptions,
    pub reasoning: Option<ModelThinkingLevel>,
    pub thinking_budgets: Option<ThinkingBudgets>,
}

impl SimpleStreamOptions {
    #[must_use]
    pub fn from_base(base: StreamOptions) -> Self {
        Self {
            base,
            reasoning: None,
            thinking_budgets: None,
        }
    }
}

pub trait ModelExt {
    fn compat_kind(&self) -> Option<CompatKind>;
    fn thinking_level_map_value(&self, level: ModelThinkingLevel) -> Option<Option<&String>>;
    fn supports_image_input(&self) -> bool;
}

impl ModelExt for Model {
    fn compat_kind(&self) -> Option<CompatKind> {
        self.compat.as_ref().and_then(|compat| compat.kind().ok())
    }

    fn thinking_level_map_value(&self, level: ModelThinkingLevel) -> Option<Option<&String>> {
        self.thinking_level_map
            .as_ref()
            .map(|map| map.get(&level).and_then(|value| value.as_ref()))
    }

    fn supports_image_input(&self) -> bool {
        self.input
            .iter()
            .any(|mode| matches!(mode, ModelInput::Image))
    }
}

#[must_use]
pub fn done_reason(reason: StopReason) -> DoneStopReason {
    match reason {
        StopReason::Stop => DoneStopReason::Stop,
        StopReason::Length => DoneStopReason::Length,
        StopReason::ToolUse => DoneStopReason::ToolUse,
        reason => panic!("stop reason {reason:?} cannot terminate a done event"),
    }
}

#[must_use]
pub fn error_reason(reason: StopReason) -> ErrorStopReason {
    match reason {
        StopReason::Aborted => ErrorStopReason::Aborted,
        _ => ErrorStopReason::Error,
    }
}

pub trait MessageExt {
    fn role(&self) -> &'static str;
}

impl MessageExt for Message {
    fn role(&self) -> &'static str {
        match self {
            Message::User(_) => "user",
            Message::Assistant(_) => "assistant",
            Message::ToolResult(_) => "toolResult",
        }
    }
}

#[must_use]
pub fn zero_model_cost() -> ModelCost {
    ModelCost {
        input: 0.0.into(),
        output: 0.0.into(),
        cache_read: 0.0.into(),
        cache_write: 0.0.into(),
    }
}

/// Returns an empty, **unreported** usage.
///
/// The zero counters are placeholders for "no provider usage was reported",
/// not an observation that the provider billed zero tokens. Call sites that
/// decoded a real provider usage object must mark it with
/// [`Usage::reported`] instead.
#[must_use]
pub fn zeroed_usage() -> Usage {
    Usage::default()
}

#[cfg(test)]
mod usage_marker_tests {
    use super::{zeroed_usage, Usage};

    #[test]
    fn zeroed_usage_is_unknown_rather_than_measured_zero() {
        let usage = zeroed_usage();
        assert_eq!(usage.input, 0);
        assert!(!usage.was_reported());
        assert!(!Usage::zero().was_reported());
    }
}

#[must_use]
pub fn usage_total_tokens(usage: &Usage) -> u64 {
    usage.input + usage.output + usage.cache_read + usage.cache_write
}
