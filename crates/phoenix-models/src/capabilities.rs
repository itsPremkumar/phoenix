//! Capability negotiation for provider requests.
//!
//! Phoenix's capability table is tri-state: `Supported`, `Unsupported`, `Unknown` and
//! `NotVerified`. This module turns that metadata into a decision *before* a request is
//! sent. An explicitly unsupported capability is always an error. A capability that is
//! merely unverified is a warning under the default policy and an error under strict mode;
//! Phoenix never guesses support from a model name, and it never silently strips a feature
//! the caller asked for.

use phoenix_core::{CapabilityState, Message, ModelDescriptor, PhoenixError, Result as PResult};
use serde::{Deserialize, Serialize};

use crate::types::{ChatRequest, ResponseFormat};

/// A capability a particular request needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityNeed {
    TextInput,
    TextOutput,
    Streaming,
    ToolCalling,
    StructuredOutput,
    ImageInput,
    FileInput,
}

impl CapabilityNeed {
    pub fn as_str(&self) -> &'static str {
        match self {
            CapabilityNeed::TextInput => "text input",
            CapabilityNeed::TextOutput => "text output",
            CapabilityNeed::Streaming => "streaming",
            CapabilityNeed::ToolCalling => "tool calling",
            CapabilityNeed::StructuredOutput => "structured output",
            CapabilityNeed::ImageInput => "image input",
            CapabilityNeed::FileInput => "file input",
        }
    }

    fn state(&self, model: &ModelDescriptor) -> CapabilityState {
        match self {
            CapabilityNeed::TextInput => model.capabilities.text_input,
            CapabilityNeed::TextOutput => model.capabilities.text_output,
            CapabilityNeed::Streaming => model.capabilities.streaming,
            CapabilityNeed::ToolCalling => model.capabilities.tool_calling,
            CapabilityNeed::StructuredOutput => model.capabilities.structured_output,
            CapabilityNeed::ImageInput => model.capabilities.image_input,
            CapabilityNeed::FileInput => model.capabilities.file_input,
        }
    }
}

/// Why a request cannot be sent exactly as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityIssueKind {
    /// The operator or the curated table says the model cannot do this.
    Unsupported,
    /// There is no evidence either way. Permissive mode warns; strict mode refuses.
    NotVerified,
    /// The estimated input is close to (or over) the model's context window.
    ContextWindow,
    /// The requested output budget exceeds the model's declared maximum.
    OutputLimit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityIssue {
    pub kind: CapabilityIssueKind,
    pub capability: CapabilityNeed,
    pub state: CapabilityState,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CapabilityReport {
    pub model_id: String,
    pub issues: Vec<CapabilityIssue>,
    pub estimated_input_tokens: u64,
}

impl CapabilityReport {
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|issue| {
            matches!(
                issue.kind,
                CapabilityIssueKind::Unsupported
                    | CapabilityIssueKind::ContextWindow
                    | CapabilityIssueKind::OutputLimit
            )
        })
    }

    pub fn warnings(&self) -> impl Iterator<Item = &CapabilityIssue> {
        self.issues
            .iter()
            .filter(|issue| matches!(issue.kind, CapabilityIssueKind::NotVerified))
    }
}

/// Inspect a request against one model's declared capabilities.
pub fn inspect(model: &ModelDescriptor, request: &ChatRequest) -> CapabilityReport {
    let mut issues = Vec::new();
    let text_tokens: u64 = request.messages.iter().map(Message::estimated_tokens).sum();
    let tool_tokens: u64 = request
        .tools
        .iter()
        .map(|tool| {
            (tool.name.len() + tool.description.len() + tool.input_schema.to_string().len()) as u64
                / 4
        })
        .sum();
    let estimated_input_tokens = text_tokens.saturating_add(tool_tokens);

    let mut require = |need: CapabilityNeed| {
        let state = need.state(model);
        match state {
            CapabilityState::Supported => {}
            CapabilityState::Unsupported | CapabilityState::Unknown => {
                issues.push(CapabilityIssue {
                    kind: CapabilityIssueKind::Unsupported,
                    capability: need,
                    state,
                    detail: format!(
                        "model `{}` declares {} as {}",
                        model.id,
                        need.as_str(),
                        state.as_str()
                    ),
                });
            }
            CapabilityState::NotVerified => issues.push(CapabilityIssue {
                kind: CapabilityIssueKind::NotVerified,
                capability: need,
                state,
                detail: format!(
                    "model `{}` has no verified {} capability; the operator may confirm it in \
                     the model configuration or enable strict mode to refuse it",
                    model.id,
                    need.as_str()
                ),
            }),
        }
    };

    require(CapabilityNeed::TextInput);
    require(CapabilityNeed::TextOutput);
    if request.stream {
        require(CapabilityNeed::Streaming);
    }
    if !request.tools.is_empty() {
        require(CapabilityNeed::ToolCalling);
    }
    if matches!(
        request.response_format,
        Some(ResponseFormat::JsonObject | ResponseFormat::JsonSchema { .. })
    ) {
        require(CapabilityNeed::StructuredOutput);
    }
    if request.messages.iter().any(|message| message.has_images()) {
        require(CapabilityNeed::ImageInput);
    }
    if request.messages.iter().any(|message| {
        message
            .parts
            .iter()
            .any(|part| matches!(part, phoenix_core::ContentPart::File { .. }))
    }) {
        require(CapabilityNeed::FileInput);
    }

    if let Some(window) = model.context_window {
        let window = window as u64;
        let ratio = estimated_input_tokens as f64 / window.max(1) as f64;
        if ratio > 1.0 {
            issues.push(CapabilityIssue {
                kind: CapabilityIssueKind::ContextWindow,
                capability: CapabilityNeed::TextInput,
                state: CapabilityState::Unsupported,
                detail: format!(
                    "the request is estimated at {estimated_input_tokens} tokens, above the \
                     model's {window}-token context window"
                ),
            });
        } else if ratio > 0.85 {
            issues.push(CapabilityIssue {
                kind: CapabilityIssueKind::ContextWindow,
                capability: CapabilityNeed::TextInput,
                state: CapabilityState::Supported,
                detail: format!(
                    "the request is estimated at {estimated_input_tokens} tokens, near the \
                     model's {window}-token context window"
                ),
            });
        }
    }
    if let (Some(requested), Some(limit)) = (request.max_tokens, model.max_output_tokens) {
        if requested > limit {
            issues.push(CapabilityIssue {
                kind: CapabilityIssueKind::OutputLimit,
                capability: CapabilityNeed::TextOutput,
                state: CapabilityState::Unsupported,
                detail: format!(
                    "the request asks for {requested} output tokens but the model allows {limit}"
                ),
            });
        }
    }

    CapabilityReport {
        model_id: model.id.clone(),
        issues,
        estimated_input_tokens,
    }
}

/// Refuse a request that cannot work as written.
///
/// `strict` controls only the unverified case. Explicitly unsupported capabilities and
/// definite context/output overflows are errors under every policy, because sending them
/// would either fail upstream or silently change the request after the caller asked for it.
pub fn enforce(
    model: &ModelDescriptor,
    request: &ChatRequest,
    strict: bool,
) -> PResult<CapabilityReport> {
    let report = inspect(model, request);
    let blocking = report.issues.iter().find(|issue| {
        matches!(
            issue.kind,
            CapabilityIssueKind::Unsupported | CapabilityIssueKind::ContextWindow
        ) || (strict && issue.kind == CapabilityIssueKind::NotVerified)
    });
    if let Some(issue) = blocking {
        return Err(PhoenixError::UnsupportedCapability {
            model: model.id.clone(),
            capability: issue.capability.as_str().to_string(),
            detail: issue.detail.clone(),
        });
    }
    if let Some(issue) = report
        .issues
        .iter()
        .find(|issue| issue.kind == CapabilityIssueKind::OutputLimit)
    {
        return Err(PhoenixError::UnsupportedCapability {
            model: model.id.clone(),
            capability: issue.capability.as_str().to_string(),
            detail: issue.detail.clone(),
        });
    }
    for warning in report.warnings() {
        tracing::warn!(model = %report.model_id, capability = warning.capability.as_str(), "{}", warning.detail);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{Capabilities, ProviderKind};
    use serde_json::json;

    fn model() -> ModelDescriptor {
        ModelDescriptor {
            id: "test".into(),
            provider: "test".into(),
            kind: ProviderKind::OpenAiCompatible,
            upstream_model: "test".into(),
            display_name: "Test".into(),
            context_window: Some(10_000),
            max_output_tokens: Some(1_000),
            capabilities: Capabilities {
                tool_calling: CapabilityState::Supported,
                structured_output: CapabilityState::Supported,
                image_input: CapabilityState::Supported,
                ..Default::default()
            },
            capability_source: phoenix_core::CapabilitySource::Configured,
            pricing: Default::default(),
            tags: Vec::new(),
            fallbacks: Vec::new(),
            fallback_mode: phoenix_core::FallbackMode::Disabled,
        }
    }

    #[test]
    fn a_supported_request_has_no_issues() {
        let request = ChatRequest::new("test", vec![Message::user("hello")]);
        let report = inspect(&model(), &request);
        assert!(report.issues.is_empty(), "{report:?}");
        assert!(!report.has_errors());
    }

    #[test]
    fn an_explicitly_unsupported_tool_capability_is_refused() {
        let mut model = model();
        model.capabilities.tool_calling = CapabilityState::Unsupported;
        let request = ChatRequest::new("test", vec![Message::user("hello")]).with_tools(vec![
            phoenix_core::ToolSpec::new(
                "read",
                "read a file",
                json!({"type": "object"}),
                phoenix_core::RiskLevel::ReadOnly,
            ),
        ]);
        let error = enforce(&model, &request, false).unwrap_err();
        assert!(matches!(error, PhoenixError::UnsupportedCapability { .. }));
    }

    #[test]
    fn unverified_capabilities_warn_by_default_and_fail_strict() {
        let mut model = model();
        model.capabilities.structured_output = CapabilityState::NotVerified;
        let mut request = ChatRequest::new("test", vec![Message::user("hello")]);
        request.response_format = Some(ResponseFormat::JsonObject);
        let report = enforce(&model, &request, false).unwrap();
        assert_eq!(report.warnings().count(), 1);
        assert!(enforce(&model, &request, true).is_err());
    }

    #[test]
    fn images_require_image_input() {
        let mut model = model();
        model.capabilities.image_input = CapabilityState::Unsupported;
        let mut message = Message::user("what is this?");
        message.parts.push(phoenix_core::ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        });
        let request = ChatRequest::new("test", vec![message]);
        assert!(enforce(&model, &request, false).is_err());
    }

    #[test]
    fn an_over_budget_request_is_refused_before_it_is_sent() {
        let mut request = ChatRequest::new("test", vec![Message::user("x".repeat(80_000))]);
        request.max_tokens = Some(2_000);
        let error = enforce(&model(), &request, false).unwrap_err();
        assert!(
            error.to_string().contains("context window") || error.to_string().contains("output")
        );
    }
}
