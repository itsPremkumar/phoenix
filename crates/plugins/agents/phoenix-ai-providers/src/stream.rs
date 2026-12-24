use std::sync::Arc;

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

fn char_count(value: &str) -> u64 {
    u64::try_from(value.chars().count()).unwrap_or(u64::MAX)
}

#[must_use]
pub fn estimated_input_tokens(context: &Context) -> u64 {
    const TOOL_ENVELOPE_CHARS: u64 = 48;
    let mut chars = context.system_prompt.as_deref().map_or(0, char_count);
    for tool in context.tools.iter().flatten() {
        chars = chars.saturating_add(
            serde_json::to_string(tool).map_or(0, |json| TOOL_ENVELOPE_CHARS + char_count(&json)),
        );
    }
    for message in &context.messages {
        chars = chars.saturating_add(match message {
            crate::types::Message::User(user) => match &user.content {
                crate::types::UserMessageContent::Text(text) => char_count(text),
                crate::types::UserMessageContent::Blocks(blocks) => {
                    user_content_block_chars(blocks)
                }
            },
            crate::types::Message::Assistant(assistant) => assistant
                .content
                .iter()
                .map(|block| match block {
                    crate::types::AssistantContent::Text(text) => char_count(&text.text),
                    crate::types::AssistantContent::Thinking(thinking) => {
                        char_count(&thinking.thinking)
                    }
                    crate::types::AssistantContent::ToolCall(call) => {
                        char_count(&call.name)
                            + serde_json::to_string(&call.arguments)
                                .map_or(0, |json| char_count(&json))
                    }
                })
                .sum(),
            crate::types::Message::ToolResult(result) => user_content_block_chars(&result.content),
        });
    }
    chars.div_ceil(4)
}

fn user_content_block_chars(blocks: &[crate::types::UserOrToolContent]) -> u64 {
    blocks
        .iter()
        .map(|block| match block {
            crate::types::UserOrToolContent::Text(text) => char_count(&text.text),
            crate::types::UserOrToolContent::Image(_) => 4_800,
            crate::types::UserOrToolContent::Raw(value) => {
                serde_json::to_string(value).map_or(0, |json| char_count(&json))
            }
        })
        .sum()
}

pub fn clamp_output_budget(model: &Model, context: &Context, options: Option<&mut StreamOptions>) {
    let Some(options) = options else {
        return;
    };
    if model.context_window == 0 {
        return;
    }
    let requested = options
        .max_tokens
        .or_else(|| default_request_max_tokens(model));
    let Some(requested) = requested else {
        return;
    };
    let available = model
        .context_window
        .saturating_sub(estimated_input_tokens(context));
    if requested > available {
        options.max_tokens = Some(available);
    }
}

/// Streams an assistant response through the provider registered for the
/// model's API.
///
/// # Errors
///
/// Returns an error when no provider is registered for the model's API or when
/// the prompt leaves no output budget within the model's context window.
pub fn stream(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<AssistantMessageEventStream, ProviderError> {
    let provider = resolve_provider(&model.api)?;
    let mut options = options;
    clamp_output_budget(model, context, options.as_mut());
    if options.as_ref().and_then(|options| options.max_tokens) == Some(0) {
        return Err(ProviderError::ContextLengthExceeded(
            "no output budget remains after accounting for the prompt; reduce the prompt or increase the context window".to_string(),
        ));
    }
    Ok(provider.stream(model, context, options.as_ref()))
}

/// Completes a request and collects the final assistant message.
///
/// # Errors
///
/// Returns the same errors as [`stream`], plus any error the provider reports
/// while producing the response.
pub async fn complete(
    model: &Model,
    context: &Context,
    options: Option<StreamOptions>,
) -> Result<AssistantMessage, ProviderError> {
    let stream = stream(model, context, options)?;
    Ok(stream.result().await)
}

/// Streams an assistant response using the simplified option set.
///
/// # Errors
///
/// Returns an error when no provider is registered for the model's API or when
/// the prompt leaves no output budget within the model's context window.
pub fn stream_simple(
    model: &Model,
    context: &Context,
    options: Option<SimpleStreamOptions>,
) -> Result<AssistantMessageEventStream, ProviderError> {
    let provider = resolve_provider(&model.api)?;
    let mut options = options;
    let simple = options.get_or_insert_with(SimpleStreamOptions::default);
    clamp_output_budget(model, context, Some(&mut simple.base));
    if simple.base.max_tokens == Some(0) {
        return Err(ProviderError::ContextLengthExceeded(
            "no output budget remains after accounting for the prompt; reduce the prompt or increase the context window".to_string(),
        ));
    }
    Ok(provider.stream_simple(model, context, options.as_ref()))
}

/// Completes a simplified request and collects the final assistant message.
///
/// # Errors
///
/// Returns the same errors as [`stream_simple`], plus any error the provider
/// reports while producing the response.
pub async fn complete_simple(
    model: &Model,
    context: &Context,
    options: Option<SimpleStreamOptions>,
) -> Result<AssistantMessage, ProviderError> {
    let stream = stream_simple(model, context, options)?;
    Ok(stream.result().await)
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
            (3_000 + 48 + char_count(&serialized)).div_ceil(4)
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
            (3_000 + char_count(&serialized)).div_ceil(4)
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
        let room = 1_000u64.saturating_sub((3_000 + 48 + char_count(&serialized)).div_ceil(4));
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
        let context = text_context(4_400); // 1,100 estimated tokens: no room left
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        // Stale premise updated: a full context must clamp to zero, not pass
        // the caller's budget through unchanged.
        assert_eq!(options.max_tokens, Some(0));
    }

    #[test]
    fn stream_fails_closed_when_output_budget_is_exhausted() {
        let model = test_model(1_000, 40_000);
        let context = text_context(4_400); // no room left in the context window
        let result = stream(
            &model,
            &context,
            Some(StreamOptions {
                max_tokens: Some(400),
                ..Default::default()
            }),
        );
        assert!(
            result.is_err(),
            "a zero output budget must not be sent to a provider"
        );
        let Err(error) = result else {
            return;
        };
        assert!(
            matches!(error, ProviderError::ContextLengthExceeded(_)),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn clamp_handles_tiny_positive_and_exhausted_rooms() {
        let model = test_model(1_000, 40_000);
        let context = text_context(3_996); // 999 estimated tokens: 1 free
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(1));

        // The resolved default budget obeys the same exhausted-room clamp.
        let context = text_context(4_400);
        let mut options = StreamOptions::default();
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(0));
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
