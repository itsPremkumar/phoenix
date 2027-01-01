use crate::env_api_keys::get_env_api_key;
use crate::event_stream::AssistantMessageEventStream;
use crate::models::clamp_thinking_level;
use crate::providers::simple_options::build_base_options;
use crate::providers::{
    merge_header_overrides, merge_optional_header_overrides, missing_api_key_stream,
};
use crate::registry::Provider;
use crate::types::{Context, Model, ModelThinkingLevel, SimpleStreamOptions, StreamOptions};
use serde_json::{json, Value};

mod convert;
mod stream;
#[cfg(test)]
mod wire_tests;

pub use stream::stream_mistral;

pub const API_MISTRAL_CONVERSATIONS: &str = "mistral-conversations";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MistralReasoningEffort {
    None,
    High,
}

impl MistralReasoningEffort {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            MistralReasoningEffort::None => "none",
            MistralReasoningEffort::High => "high",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MistralPromptMode {
    Reasoning,
}

impl MistralPromptMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            MistralPromptMode::Reasoning => "reasoning",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MistralToolChoice {
    Auto,
    None,
    Any,
    Required,
    Tool { name: String },
}

impl MistralToolChoice {
    fn to_json(&self) -> Value {
        match self {
            MistralToolChoice::Auto => json!("auto"),
            MistralToolChoice::None => json!("none"),
            MistralToolChoice::Any => json!("any"),
            MistralToolChoice::Required => json!("required"),
            MistralToolChoice::Tool { name } => {
                json!({ "type": "function", "function": { "name": name } })
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MistralOptions {
    pub base: StreamOptions,
    pub tool_choice: Option<MistralToolChoice>,
    pub prompt_mode: Option<MistralPromptMode>,
    pub reasoning_effort: Option<MistralReasoningEffort>,
}

impl MistralOptions {
    #[must_use]
    pub fn from_base(base: StreamOptions) -> Self {
        Self {
            base,
            tool_choice: None,
            prompt_mode: None,
            reasoning_effort: None,
        }
    }
}

pub(crate) fn build_request_headers(
    model: &Model,
    options: &MistralOptions,
    api_key: &str,
) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> =
        vec![("authorization".into(), format!("Bearer {api_key}"))];
    merge_header_overrides(
        &mut headers,
        model
            .headers
            .iter()
            .flatten()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    merge_optional_header_overrides(&mut headers, options.base.headers.as_ref());
    if let Some(session_id) = &options.base.session_id {
        if !headers.iter().any(|(name, _)| name == "x-affinity") {
            headers.push(("x-affinity".into(), session_id.clone()));
        }
    }
    headers
}

fn uses_reasoning_effort(model: &Model) -> bool {
    model.id == "mistral-small-2603"
        || model.id == "mistral-small-latest"
        || model.id == "mistral-medium-3.5"
}

fn uses_prompt_mode_reasoning(model: &Model) -> bool {
    model.reasoning && !uses_reasoning_effort(model)
}

fn map_reasoning_effort(model: &Model, level: ModelThinkingLevel) -> MistralReasoningEffort {
    let mapped = model
        .thinking_level_map
        .as_ref()
        .and_then(|map| map.get(&level))
        .cloned()
        .flatten();
    match mapped.as_deref() {
        Some("none") => MistralReasoningEffort::None,
        _ => MistralReasoningEffort::High,
    }
}

#[must_use]
pub fn stream_simple_mistral(
    model: &Model,
    context: &Context,
    options: Option<&SimpleStreamOptions>,
) -> AssistantMessageEventStream {
    let api_key = options
        .and_then(|options| options.base.api_key.clone())
        .filter(|key| !key.is_empty())
        .or_else(|| get_env_api_key(&model.provider));
    let Some(api_key) = api_key else {
        return missing_api_key_stream(model, API_MISTRAL_CONVERSATIONS);
    };

    let base = build_base_options(model, options, Some(&api_key));
    let clamped_reasoning = options
        .and_then(|options| options.reasoning)
        .map(|reasoning| clamp_thinking_level(model, reasoning));
    let reasoning = match clamped_reasoning {
        Some(ModelThinkingLevel::Off) | None => None,
        Some(level) => Some(level),
    };
    let should_use_reasoning = model.reasoning && reasoning.is_some();

    let stream_options = MistralOptions {
        base,
        tool_choice: None,
        prompt_mode: if should_use_reasoning && uses_prompt_mode_reasoning(model) {
            Some(MistralPromptMode::Reasoning)
        } else {
            None
        },
        reasoning_effort: reasoning
            .filter(|_| should_use_reasoning && uses_reasoning_effort(model))
            .map(|level| map_reasoning_effort(model, level)),
    };
    stream_mistral(model, context, Some(&stream_options))
}

#[derive(Debug)]
pub struct MistralConversationsProvider;

impl Provider for MistralConversationsProvider {
    fn api(&self) -> &str {
        API_MISTRAL_CONVERSATIONS
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&StreamOptions>,
    ) -> AssistantMessageEventStream {
        let options = options.map(|base| MistralOptions::from_base(base.clone()));
        stream_mistral(model, context, options.as_ref())
    }

    fn stream_simple(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&SimpleStreamOptions>,
    ) -> AssistantMessageEventStream {
        stream_simple_mistral(model, context, options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_authorization_replaces_the_default() {
        let authorizations = |model: &Model, caller: Option<&str>| {
            let options = MistralOptions {
                base: StreamOptions {
                    headers: caller.map(|token| {
                        std::collections::HashMap::from([(
                            "Authorization".to_string(),
                            format!("Bearer {token}"),
                        )])
                    }),
                    ..Default::default()
                },
                ..Default::default()
            };
            build_request_headers(model, &options, "default-key")
                .into_iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .collect::<Vec<_>>()
        };
        let mut model = Model {
            id: "mistral-small-2603".into(),
            name: "mistral-small".into(),
            api: "mistral-conversations".into(),
            provider: "mistral".into(),
            base_url: "https://api.mistral.ai".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![crate::types::ModelInput::Text],
            cost: crate::types::zero_model_cost(),
            context_window: 128_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };
        assert_eq!(
            authorizations(&model, None),
            vec![(
                "authorization".to_string(),
                "Bearer default-key".to_string()
            )]
        );
        assert_eq!(
            authorizations(&model, Some("caller-token")),
            vec![(
                "Authorization".to_string(),
                "Bearer caller-token".to_string()
            )]
        );
        model.headers = Some(std::collections::BTreeMap::from([(
            "AUTHORIZATION".to_string(),
            "Bearer model-token".to_string(),
        )]));
        assert_eq!(
            authorizations(&model, None),
            vec![(
                "AUTHORIZATION".to_string(),
                "Bearer model-token".to_string()
            )]
        );
    }

    #[test]
    fn tool_choice_serializes() {
        assert_eq!(MistralToolChoice::Auto.to_json(), json!("auto"));
        assert_eq!(
            MistralToolChoice::Tool {
                name: "grep".into()
            }
            .to_json(),
            json!({ "type": "function", "function": { "name": "grep" } })
        );
    }

    #[test]
    fn reasoning_effort_uses_thinking_level_map() {
        let model = Model {
            id: "mistral-small-2603".into(),
            name: "mistral-small".into(),
            api: "mistral-conversations".into(),
            provider: "mistral".into(),
            base_url: "https://api.mistral.ai".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![crate::types::ModelInput::Text],
            cost: crate::types::zero_model_cost(),
            context_window: 128_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };
        assert!(uses_reasoning_effort(&model));
        assert_eq!(
            map_reasoning_effort(&model, ModelThinkingLevel::High),
            MistralReasoningEffort::High
        );
    }
}
