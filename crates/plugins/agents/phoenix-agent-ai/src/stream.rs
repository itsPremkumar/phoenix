//! Legacy A-stack streaming facade.
//!
//! DEPRECATED (W3, master plan §8.3): the default `stream` / `complete` entry
//! points keep their legacy 12-kind `AssistantMessageEvent` and u64 `Usage`
//! shapes. Canonical consumers should use `stream_canonical` /
//! `complete_canonical`, which delegate here and lift the result through
//! `crate::canonical_bridge`. Canonical paths:
//! `phoenix_provider_contracts::events` and `::usage_marker`.

// Byte-identical helpers live canonically in phoenix-ai-providers::stream;
// imported here so call sites are unchanged.
pub(crate) use phoenix_ai_providers::stream::{clamp_output_budget, estimated_input_tokens};

use std::sync::Arc;

use crate::canonical_bridge;
use crate::event_stream::AssistantMessageEventStream;
use crate::providers::simple_options::default_request_max_tokens;
use crate::registry::{ensure_builtins, get_api_provider};
use crate::types::{AssistantMessage, Context, Model, SimpleStreamOptions, StreamOptions};
use crate::utils_inner::ProviderError;

fn resolve_provider(api: &str) -> Result<Arc<dyn crate::registry::Provider>, ProviderError> {
    ensure_builtins();
    get_api_provider(api)
        .ok_or_else(|| ProviderError::Message(format!("No API provider registered for api: {api}")))
}


fn user_content_block_chars(blocks: &[crate::types::UserOrToolContent]) -> u64 {
    blocks
        .iter()
        .map(|block| match block {
            crate::types::UserOrToolContent::Text(text) => text.text.chars().count() as u64,
            crate::types::UserOrToolContent::Image(_) => 4_800,
            crate::types::UserOrToolContent::Raw(value) => {
                serde_json::to_string(value).map_or(0, |json| json.chars().count() as u64)
            }
        })
        .sum()
}


pub fn stream(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<AssistantMessageEventStream, ProviderError> {
    let provider = resolve_provider(&model.api)?;
    let mut options = options;
    clamp_output_budget(model, context, options.as_mut());
    Ok(provider.stream(model, context, options.as_ref()))
}

pub async fn complete(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<AssistantMessage, ProviderError> {
    let stream = stream(model, context, options)?;
    Ok(stream.result().await)
}

pub fn stream_simple(
    model: &Model,
    context: &Context,
    options: Option<SimpleStreamOptions>,
) -> Result<AssistantMessageEventStream, ProviderError> {
    let provider = resolve_provider(&model.api)?;
    let mut options = options;
    let simple = options.get_or_insert_with(SimpleStreamOptions::default);
    clamp_output_budget(model, context, Some(&mut simple.base));
    Ok(provider.stream_simple(model, context, options.as_ref()))
}

pub async fn complete_simple(
    model: &Model,
    context: &Context,
    options: Option<SimpleStreamOptions>,
) -> Result<AssistantMessage, ProviderError> {
    let stream = stream_simple(model, context, options)?;
    Ok(stream.result().await)
}

/// Canonical-version of [`stream`]: the legacy producer is unchanged and the
/// event stream is lifted through the thin adapter.
pub fn stream_canonical(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<crate::canonical_events::AssistantMessageEventStream, ProviderError> {
    Ok(canonical_bridge::upgrade_stream(stream(model, context, options)?))
}

/// Canonical-version of [`complete`].
pub async fn complete_canonical(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<crate::canonical_events::AssistantMessage, ProviderError> {
    Ok(stream_canonical(model, context, options)?.result().await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        AssistantContent, AssistantMessage, ImageContent, TextContent, ThinkingContent, ToolCall,
        ToolResultMessage, Usage, UserMessage, UserMessageContent, UserOrToolContent,
    };
    use serde_json::json;
    use serde_json::Map;

    fn test_model(context_window: u64, max_tokens: u64) -> Model {
        serde_json::from_value(json!({
            "id": "m", "name": "m", "api": "openai-completions", "provider": "p",
            "baseUrl": "http://localhost", "reasoning": false, "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": context_window, "maxTokens": max_tokens,
        }))
        .expect("test model")
    }

    fn text_context(chars: usize) -> Context {
        Context {
            system_prompt: None,
            messages: vec![crate::types::Message::User(UserMessage {
                content: UserMessageContent::Text("x".repeat(chars)),
                timestamp: 0,
                rest: Map::default(),
            })],
            tools: None,
        }
    }

    #[test]
    fn the_estimate_counts_the_serialized_tool_schemas() {
        let tool: crate::types::Tool = serde_json::from_value(json!({
            "name": "lookup",
            "description": "x".repeat(1_600),
            "parameters": {"type": "object"}
        }))
        .expect("tool parses");
        let serialized = serde_json::to_string(&tool).expect("tool serializes");
        let mut context = text_context(3_000);
        context.tools = Some(vec![tool]);
        assert_eq!(
            estimated_input_tokens(&context),
            (3_000 + 48 + serialized.chars().count() as u64).div_ceil(4)
        );
    }

    #[test]
    fn the_estimate_counts_raw_blocks_as_their_serialized_json() {
        let value = json!({"unmodeled": "y".repeat(4_000)});
        let serialized = serde_json::to_string(&value).expect("value serializes");
        let mut context = text_context(3_000);
        context
            .messages
            .push(crate::types::Message::User(UserMessage {
                content: UserMessageContent::Blocks(vec![UserOrToolContent::Raw(value)]),
                timestamp: 0,
                rest: Map::default(),
            }));
        assert_eq!(
            estimated_input_tokens(&context),
            (3_000 + serialized.chars().count() as u64).div_ceil(4)
        );
    }

    #[test]
    fn tool_schemas_shrink_the_room_the_clamp_leaves() {
        let model = test_model(1_000, 40_000);
        let mut context = text_context(3_000);
        let tool: crate::types::Tool = serde_json::from_value(json!({
            "name": "lookup",
            "description": "x".repeat(400),
            "parameters": {"type": "object"}
        }))
        .expect("tool parses");
        let serialized = serde_json::to_string(&tool).expect("tool serializes");
        context.tools = Some(vec![tool]);
        let mut options = StreamOptions {
            max_tokens: Some(250),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        let room =
            1_000u64.saturating_sub((3_000 + 48 + serialized.chars().count() as u64).div_ceil(4));
        assert_eq!(options.max_tokens, Some(room));
        assert!(room > 0 && room < 250);
    }

    #[test]
    fn clamp_shrinks_an_unsatisfiable_output_budget() {
        let model = test_model(1_000, 40_000);
        let context = text_context(3_000);
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(250));
    }

    #[test]
    fn clamp_resolves_the_default_budget_when_none_set() {
        let model = test_model(1_000, 40_000);
        let context = text_context(3_600);
        let mut options = StreamOptions::default();
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(100));
    }

    #[test]
    fn satisfiable_requests_pass_through_unchanged() {
        let model = test_model(1_000, 40_000);
        let context = text_context(3_000);
        let mut options = StreamOptions {
            max_tokens: Some(200),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(200));
        let model = test_model(100_000, 4_096);
        let mut options = StreamOptions::default();
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, None);
    }

    #[test]
    fn clamp_takes_whatever_room_exists() {
        let model = test_model(1_000, 40_000);
        let context = text_context(3_000);
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(250));
        let context = text_context(4_400);
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(400));
    }

    #[test]
    fn unknown_window_and_missing_options_leave_the_request_alone() {
        let model = test_model(0, 40_000);
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &text_context(9_000), Some(&mut options));
        assert_eq!(options.max_tokens, Some(400));
        let model = test_model(1_000, 0);
        let mut options = StreamOptions::default();
        clamp_output_budget(&model, &text_context(4_200), Some(&mut options));
        assert_eq!(options.max_tokens, None);
    }

    #[test]
    fn estimator_counts_text_thinking_tool_calls_and_images() {
        let context = Context {
            system_prompt: Some("1234".to_string()),
            messages: vec![
                crate::types::Message::User(UserMessage {
                    content: UserMessageContent::Blocks(vec![
                        UserOrToolContent::Text(TextContent {
                            text: "12345678".to_string(),
                            text_signature: None,
                            rest: Map::default(),
                        }),
                        UserOrToolContent::Image(ImageContent {
                            data: "QQ==".to_string(),
                            mime_type: "image/png".to_string(),
                            rest: Map::default(),
                        }),
                    ]),
                    timestamp: 0,
                    rest: Map::default(),
                }),
                crate::types::Message::Assistant(AssistantMessage {
                    content: vec![
                        AssistantContent::Thinking(ThinkingContent {
                            thinking: "12345678".to_string(),
                            thinking_signature: None,
                            redacted: None,
                            rest: Map::default(),
                        }),
                        AssistantContent::ToolCall(ToolCall {
                            id: "c".to_string(),
                            name: "bash".to_string(),
                            arguments: json!({"code": "ls"}).as_object().cloned().unwrap(),
                            thought_signature: None,
                            rest: Map::default(),
                        }),
                    ],
                    api: "openai-completions".into(),
                    provider: "p".into(),
                    model: "m".into(),
                    response_model: None,
                    response_id: None,
                    diagnostics: None,
                    usage: Usage::default(),
                    stop_reason: crate::types::StopReason::Stop,
                    stop_reason_raw: None,
                    error_message: None,
                    timestamp: 0,
                    rest: Map::default(),
                }),
                crate::types::Message::ToolResult(ToolResultMessage {
                    tool_call_id: "c".to_string(),
                    tool_name: "bash".to_string(),
                    content: vec![UserOrToolContent::Text(TextContent {
                        text: "12345678".to_string(),
                        text_signature: None,
                        rest: Map::default(),
                    })],
                    details: None,
                    is_error: false,
                    timestamp: 0,
                    rest: Map::default(),
                }),
            ],
            tools: None,
        };
        assert_eq!(estimated_input_tokens(&context), 1 + 2 + 1_200 + 2 + 5 + 2);
    }
}
