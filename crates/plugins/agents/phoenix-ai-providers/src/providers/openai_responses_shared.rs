use serde_json::{json, Map, Value};

use crate::providers::transform_messages::transform_messages_with_normalizer;
use crate::types::{
    AssistantContent, AssistantMessage, Context, Model, ModelExt, OnResponseHook, ProviderResponse,
    TextSignaturePhase, Tool,
};
use crate::utils_inner::hash::short_hash;
use crate::utils_inner::http::HttpResponse;
use crate::utils_inner::sanitize_unicode::sanitize_surrogates;
use crate::utils_inner::stream_failure::ProviderError;

pub use crate::providers::openai_responses_hooks::ReasoningSummary;
pub use crate::providers::openai_responses_stream::{
    apply_service_tier_pricing, ResponsesStreamHooks, ResponsesStreamProcessor,
};

pub(crate) async fn response_request_id_or_error(
    response: &mut HttpResponse,
    on_response: Option<&OnResponseHook>,
    model: &Model,
) -> Result<Option<String>, ProviderError> {
    if let Some(on_response) = on_response {
        on_response(
            ProviderResponse {
                status: response.status,
                headers: response.headers.clone().into_iter().collect(),
            },
            model,
        );
    }
    let request_id = response.headers.get("x-request-id").cloned();

    if response.status >= 400 {
        let body = response.read_all_text().await?;
        return Err(ProviderError::from_http_status_body(
            response.status,
            &body,
            response.headers.clone(),
        ));
    }

    Ok(request_id)
}

pub(crate) fn encode_text_signature_v1(id: &str, phase: Option<TextSignaturePhase>) -> String {
    let mut payload = Map::new();
    payload.insert("v".into(), json!(1));
    payload.insert("id".into(), json!(id));
    if let Some(phase) = phase {
        payload.insert("phase".into(), json!(phase));
    }
    Value::Object(payload).to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedTextSignature {
    pub id: String,
    pub phase: Option<TextSignaturePhase>,
}

fn parse_text_signature(signature: Option<&str>) -> Option<ParsedTextSignature> {
    let signature = signature?;
    if signature.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<Value>(signature) {
            if parsed.get("v") == Some(&json!(1)) {
                if let Some(id) = parsed.get("id").and_then(|value| value.as_str()) {
                    let phase = match parsed.get("phase").and_then(|value| value.as_str()) {
                        Some("commentary") => Some(TextSignaturePhase::Commentary),
                        Some("final_answer") => Some(TextSignaturePhase::FinalAnswer),
                        _ => None,
                    };
                    return Some(ParsedTextSignature {
                        id: id.to_string(),
                        phase,
                    });
                }
            }
        }
    }
    Some(ParsedTextSignature {
        id: signature.to_string(),
        phase: None,
    })
}

pub const OPENAI_TOOL_CALL_PROVIDERS: [&str; 3] = ["openai", "openai-codex", "opencode"];
pub const AZURE_TOOL_CALL_PROVIDERS: [&str; 4] = [
    "openai",
    "openai-codex",
    "opencode",
    "azure-openai-responses",
];

#[derive(Clone, Copy, Debug, Default)]
pub struct ConvertResponsesMessagesOptions {
    pub include_system_prompt: bool,
}

impl ConvertResponsesMessagesOptions {
    #[must_use]
    pub fn include_system_prompt() -> Self {
        Self {
            include_system_prompt: true,
        }
    }
}

fn normalize_id_part(part: &str) -> String {
    let sanitized: String = part
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut normalized: String = sanitized.chars().take(64).collect();
    while normalized.ends_with('_') {
        normalized.pop();
    }
    normalized
}

fn build_foreign_responses_item_id(item_id: &str) -> String {
    let normalized = format!("fc_{}", short_hash(item_id));
    if normalized.len() > 64 {
        normalized.chars().take(64).collect()
    } else {
        normalized
    }
}

#[allow(clippy::too_many_lines)]
#[must_use]
pub fn convert_responses_messages(
    model: &Model,
    context: &Context,
    allowed_tool_call_providers: &[&str],
    options: ConvertResponsesMessagesOptions,
) -> Vec<Value> {
    use crate::types::{Message, UserMessageContent};
    let mut messages: Vec<Value> = Vec::new();

    let normalize_tool_call_id = |id: &str, source: &AssistantMessage| -> String {
        if !allowed_tool_call_providers.contains(&model.provider.as_str()) {
            return normalize_id_part(id);
        }
        if !id.contains('|') {
            return normalize_id_part(id);
        }
        let (call_id, item_id) = id.split_once('|').unwrap_or((id, ""));
        let normalized_call_id = normalize_id_part(call_id);
        let is_foreign_tool_call = source.provider != model.provider || source.api != model.api;
        let mut normalized_item_id = if is_foreign_tool_call {
            build_foreign_responses_item_id(item_id)
        } else {
            normalize_id_part(item_id)
        };
        if !normalized_item_id.starts_with("fc_") {
            normalized_item_id = normalize_id_part(&format!("fc_{normalized_item_id}"));
        }
        format!("{normalized_call_id}|{normalized_item_id}")
    };

    let transformed =
        transform_messages_with_normalizer(&context.messages, model, &|id, _model, source| {
            Some(normalize_tool_call_id(id, source))
        });

    let include_system_prompt = options.include_system_prompt;
    if include_system_prompt {
        if let Some(system_prompt) = &context.system_prompt {
            let role = if model.reasoning {
                "developer"
            } else {
                "system"
            };
            messages.push(json!({
                "role": role,
                "content": sanitize_surrogates(system_prompt),
            }));
        }
    }

    for (msg_index, msg) in transformed.iter().enumerate() {
        match msg {
            Message::User(user) => match &user.content {
                UserMessageContent::Text(text) => messages.push(json!({
                    "role": "user",
                    "content": [{ "type": "input_text", "text": sanitize_surrogates(text) }],
                })),
                UserMessageContent::Blocks(blocks) => {
                    let content_items: Vec<Value> = blocks
                        .iter()
                        .map(|item| match crate::types::user_block_payload(item) {
                            crate::types::UserBlockPayload::Text(text) => json!({
                                "type": "input_text",
                                "text": sanitize_surrogates(text),
                            }),
                            crate::types::UserBlockPayload::Image { data, mime_type } => json!({
                                "type": "input_image",
                                "detail": "auto",
                                "image_url": format!("data:{mime_type};base64,{data}"),
                            }),
                            crate::types::UserBlockPayload::Opaque(json) => json!({
                                "type": "input_text",
                                "text": sanitize_surrogates(&json),
                            }),
                        })
                        .collect();
                    if content_items.is_empty() {
                        continue;
                    }
                    messages.push(json!({
                        "role": "user",
                        "content": content_items,
                    }));
                }
            },
            Message::Assistant(assistant) => {
                let mut output: Vec<Value> = Vec::new();
                let model_id = model.id.as_str();
                let is_different_model = assistant.model != model_id
                    && assistant.provider == model.provider
                    && assistant.api == model.api;

                for block in &assistant.content {
                    match block {
                        AssistantContent::Thinking(thinking) => {
                            if let Some(signature) = &thinking.thinking_signature {
                                if let Ok(mut reasoning_item) =
                                    serde_json::from_str::<Value>(signature)
                                {
                                    if model.provider == "xai" {
                                        if let Some(item) = reasoning_item.as_object_mut() {
                                            item.remove("status");
                                        }
                                    }
                                    output.push(reasoning_item);
                                }
                            }
                        }
                        AssistantContent::Text(text) => {
                            let parsed_signature =
                                parse_text_signature(text.text_signature.as_deref());
                            let msg_id = match parsed_signature
                                .as_ref()
                                .filter(|signature| !signature.id.is_empty())
                            {
                                None => format!("msg_{msg_index}"),
                                Some(signature) => {
                                    if signature.id.len() > 64 {
                                        format!("msg_{}", short_hash(&signature.id))
                                    } else {
                                        signature.id.clone()
                                    }
                                }
                            };
                            let mut entry = Map::new();
                            entry.insert("type".into(), json!("message"));
                            entry.insert("role".into(), json!("assistant"));
                            entry.insert(
                                "content".into(),
                                json!([{
                                    "type": "output_text",
                                    "text": sanitize_surrogates(&text.text),
                                    "annotations": [],
                                }]),
                            );
                            entry.insert("status".into(), json!("completed"));
                            entry.insert("id".into(), json!(msg_id));
                            if let Some(signature) = &parsed_signature {
                                if let Some(phase) = signature.phase {
                                    entry.insert("phase".into(), json!(phase));
                                }
                            }
                            output.push(Value::Object(entry));
                        }
                        AssistantContent::ToolCall(tool_call) => {
                            let (call_id, item_id) = match tool_call.id.split_once('|') {
                                Some((call_id, item_id)) => {
                                    (call_id, (!item_id.is_empty()).then_some(item_id))
                                }
                                None => (tool_call.id.as_str(), None),
                            };
                            let mut entry = Map::new();
                            entry.insert("type".into(), json!("function_call"));
                            let omit_id = item_id.is_none()
                                || (is_different_model
                                    && item_id.is_some_and(|id| id.starts_with("fc_")));
                            if !omit_id {
                                entry.insert("id".into(), json!(item_id.unwrap_or_default()));
                            }
                            entry.insert("call_id".into(), json!(call_id));
                            entry.insert("name".into(), json!(tool_call.name));
                            entry.insert(
                                "arguments".into(),
                                json!(Value::Object(tool_call.arguments.clone()).to_string()),
                            );
                            output.push(Value::Object(entry));
                        }
                    }
                }
                if output.is_empty() {
                    continue;
                }
                messages.extend(output);
            }
            Message::ToolResult(tool_result) => {
                messages.push(tool_result_item(tool_result, model));
            }
        }
    }

    messages
}

fn tool_result_item(tool_result: &crate::types::ToolResultMessage, model: &Model) -> Value {
    use crate::types::UserOrToolContent;
    let text_result = tool_result
        .content
        .iter()
        .filter_map(|block| match block {
            UserOrToolContent::Text(text) => Some(text.text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let has_images = tool_result
        .content
        .iter()
        .any(|block| matches!(block, UserOrToolContent::Image(_)));
    let has_text = !text_result.is_empty();
    let call_id = tool_result
        .tool_call_id
        .split('|')
        .next()
        .unwrap_or_default();

    let output_value = if has_images && model.supports_image_input() {
        let mut content_parts: Vec<Value> = Vec::new();
        if has_text {
            content_parts.push(json!({
                "type": "input_text",
                "text": sanitize_surrogates(&text_result),
            }));
        }
        for block in &tool_result.content {
            if let UserOrToolContent::Image(image) = block {
                content_parts.push(json!({
                    "type": "input_image",
                    "detail": "auto",
                    "image_url": format!("data:{};base64,{}", image.mime_type, image.data),
                }));
            }
        }
        json!(content_parts)
    } else {
        json!(sanitize_surrogates(if has_text {
            text_result.as_str()
        } else if has_images {
            "(see attached image)"
        } else {
            ""
        }))
    };

    json!({
        "type": "function_call_output",
        "call_id": call_id,
        "output": output_value,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct ConvertResponsesToolsOptions {
    pub strict: Option<bool>,
}

#[must_use]
pub fn convert_responses_tools(
    tools: &[Tool],
    options: ConvertResponsesToolsOptions,
) -> Vec<Value> {
    let strict = options.strict.unwrap_or(false);
    tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
                "strict": strict,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::merge_header_overrides;
    use crate::providers::merge_optional_header_overrides;
    use crate::test_support::{assert_no_empty_ids, user_message as user};
    use crate::types::{
        Message, StopReason, TextContent, ToolCall, ToolResultMessage, Usage, UserOrToolContent,
    };

    #[test]
    fn header_overrides_replace_all_case_insensitive_matches_and_append_in_order() {
        let mut model = codex_model();
        model.headers = Some(std::collections::BTreeMap::from([
            ("AUTHORIZATION".to_string(), "Bearer model".to_string()),
            ("x-existing".to_string(), "kept".to_string()),
        ]));
        let mut headers = crate::providers::openai_shared::build_base_headers("default", &model);
        let caller_headers = std::collections::HashMap::from([(
            "authorization".to_string(),
            "Bearer caller".to_string(),
        )]);
        merge_optional_header_overrides(&mut headers, Some(&caller_headers));
        merge_header_overrides(&mut headers, [("x-request", "request-value")]);

        assert_eq!(
            headers,
            vec![
                ("x-existing".to_string(), "kept".to_string()),
                ("authorization".to_string(), "Bearer caller".to_string()),
                ("x-request".to_string(), "request-value".to_string()),
            ]
        );
    }

    fn codex_model() -> Model {
        Model {
            id: "gpt-5.1-codex".into(),
            name: "gpt-5.1-codex".into(),
            api: "openai-codex-responses".into(),
            provider: "openai-codex".into(),
            base_url: "https://chatgpt.com/backend-api".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![crate::types::ModelInput::Text],
            cost: crate::types::zero_model_cost(),
            context_window: 400_000,
            max_tokens: 128_000,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        }
    }

    fn assistant(content: Vec<AssistantContent>, model_id: &str) -> Message {
        Message::Assistant(AssistantMessage {
            content,
            api: "openai-codex-responses".into(),
            provider: "openai-codex".into(),
            model: model_id.into(),
            response_model: None,
            response_id: None,
            diagnostics: None,
            usage: Usage::default(),
            stop_reason: StopReason::ToolUse,
            stop_reason_raw: None,
            error_message: None,
            timestamp: 0,
            rest: Map::default(),
        })
    }

    fn tool_call(id: &str) -> AssistantContent {
        AssistantContent::ToolCall(ToolCall {
            id: id.into(),
            name: "bash".into(),
            arguments: [("cmd".to_string(), json!("ls"))].into_iter().collect(),
            thought_signature: None,
            rest: Map::default(),
        })
    }

    fn text_block(text: &str, signature: Option<&str>) -> AssistantContent {
        AssistantContent::Text(TextContent {
            text: text.into(),
            text_signature: signature.map(str::to_string),
            rest: Map::default(),
        })
    }

    fn tool_result(tool_call_id: &str) -> Message {
        Message::ToolResult(ToolResultMessage {
            tool_call_id: tool_call_id.into(),
            tool_name: "bash".into(),
            content: vec![UserOrToolContent::Text(TextContent {
                text: "ok".into(),
                text_signature: None,
                rest: Map::default(),
            })],
            details: None,
            is_error: false,
            timestamp: 0,
            rest: Map::default(),
        })
    }

    fn convert(model: &Model, messages: Vec<Message>) -> Vec<Value> {
        convert_responses_messages(
            model,
            &Context {
                system_prompt: None,
                messages,
                tools: None,
            },
            &OPENAI_TOOL_CALL_PROVIDERS,
            ConvertResponsesMessagesOptions {
                include_system_prompt: false,
            },
        )
    }

    #[test]
    fn pipe_less_tool_call_id_omits_item_id() {
        let items = convert(
            &codex_model(),
            vec![
                user("hi"),
                assistant(vec![tool_call("call_x")], "gpt-5.1-codex"),
                tool_result("call_x"),
            ],
        );
        assert_no_empty_ids(&items);
        assert_eq!(
            items,
            vec![
                json!({
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "hi" }],
                }),
                json!({
                    "type": "function_call",
                    "call_id": "call_x",
                    "name": "bash",
                    "arguments": "{\"cmd\":\"ls\"}",
                }),
                json!({
                    "type": "function_call_output",
                    "call_id": "call_x",
                    "output": "ok",
                }),
            ]
        );
    }

    #[test]
    fn empty_item_id_segment_omits_item_id() {
        let items = convert(
            &codex_model(),
            vec![
                user("hi"),
                assistant(vec![tool_call("call_x|")], "gpt-5.1-codex"),
                tool_result("call_x|"),
            ],
        );
        assert_no_empty_ids(&items);
        let function_call = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("function_call"));
        let Some(function_call) = function_call else {
            panic!("missing function_call item in {items:?}");
        };
        assert!(function_call.get("id").is_none());
        assert_eq!(function_call.get("call_id"), Some(&json!("call_x")));
    }

    #[test]
    fn empty_tool_call_id_omits_item_id() {
        let items = convert(
            &codex_model(),
            vec![
                user("hi"),
                assistant(vec![tool_call("")], "gpt-5.1-codex"),
                tool_result(""),
            ],
        );
        let function_call = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("function_call"));
        let Some(function_call) = function_call else {
            panic!("missing function_call item in {items:?}");
        };
        assert!(function_call.get("id").is_none());
        assert_eq!(function_call.get("call_id"), Some(&json!("")));
    }

    #[test]
    fn different_model_fc_item_id_is_omitted() {
        let items = convert(
            &codex_model(),
            vec![
                user("a"),
                assistant(vec![tool_call("call_x|fc_y")], "gpt-5"),
                tool_result("call_x|fc_y"),
            ],
        );
        let function_call = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("function_call"));
        let Some(function_call) = function_call else {
            panic!("missing function_call item in {items:?}");
        };
        assert!(function_call.get("id").is_none());
        assert_eq!(function_call.get("call_id"), Some(&json!("call_x")));
    }

    #[test]
    fn piped_tool_call_id_keeps_item_id() {
        let items = convert(
            &codex_model(),
            vec![
                user("hi"),
                assistant(vec![tool_call("call_x|fc_y")], "gpt-5.1-codex"),
                tool_result("call_x|fc_y"),
            ],
        );
        assert_no_empty_ids(&items);
        let function_call = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("function_call"));
        let Some(function_call) = function_call else {
            panic!("missing function_call item in {items:?}");
        };
        assert_eq!(function_call.get("id"), Some(&json!("fc_y")));
        assert_eq!(function_call.get("call_id"), Some(&json!("call_x")));
    }

    #[test]
    fn message_without_signature_uses_index_fallback_id() {
        let items = convert(
            &codex_model(),
            vec![
                user("a"),
                assistant(vec![text_block("one", None)], "gpt-5.1-codex"),
            ],
        );
        let message = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("message"));
        let Some(message) = message else {
            panic!("missing message item in {items:?}");
        };
        assert_eq!(message.get("id"), Some(&json!("msg_1")));
    }

    #[test]
    fn message_with_empty_signature_id_uses_index_fallback() {
        let signature = "{\"v\":1,\"id\":\"\"}";
        let items = convert(
            &codex_model(),
            vec![
                user("a"),
                assistant(vec![text_block("hello", Some(signature))], "gpt-5.1-codex"),
            ],
        );
        let message = items
            .iter()
            .find(|item| item.get("type").and_then(Value::as_str) == Some("message"));
        let Some(message) = message else {
            panic!("missing message item in {items:?}");
        };
        assert_eq!(message.get("id"), Some(&json!("msg_1")));
    }
}
