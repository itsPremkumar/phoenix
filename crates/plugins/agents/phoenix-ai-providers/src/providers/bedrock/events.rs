//! Legacy A-stack Bedrock event handler.
//!
//! DEPRECATED (W3, master plan §8.3): usage presence/total decisions go through
//! `crate::providers::usage_guard`, a thin adapter over the canonical
//! `phoenix_provider_contracts::usage_marker` helpers. The previously absent
//! guard is now the same field-presence check used by the other parsers.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::event_stream::{AssistantMessageEvent, AssistantMessageEventWriter};
use crate::models::calculate_cost;
use crate::providers::bedrock::{bedrock_exception_message, map_stop_reason};
use crate::providers::usage_guard;
use crate::types::{
    AssistantContent, AssistantMessage, Model, StopReason, TextContent, ThinkingContent, ToolCall,
};
use crate::utils_inner::json_parse::{parse_streaming_json, StreamingJsonAccumulator};
use crate::utils_inner::stream_failure::ProviderError;

/// Provider-specific field list for the shared presence guard.
const USAGE_FIELDS: &[&str] = &[
    "inputTokens",
    "outputTokens",
    "cacheReadInputTokens",
    "cacheWriteInputTokens",
    "totalTokens",
];

pub(crate) struct BedrockStreamState {
    slots: HashMap<u64, BlockSlot>,
}

enum BlockSlot {
    Text {
        index: usize,
    },
    Thinking {
        index: usize,
    },
    ToolUse {
        index: usize,
        partial_json: StreamingJsonAccumulator,
    },
}

impl BedrockStreamState {
    pub(crate) fn new() -> Self {
        Self {
            slots: HashMap::new(),
        }
    }

    pub(crate) fn settle_partial_tool_calls(&mut self, output: &mut AssistantMessage) {
        for slot in self.slots.values_mut() {
            let BlockSlot::ToolUse {
                index,
                partial_json,
            } = slot
            else {
                continue;
            };
            let Some(Value::Object(map)) = partial_json.flush() else {
                continue;
            };
            if let Some(AssistantContent::ToolCall(block)) = output.content.get_mut(*index) {
                block.arguments = map;
            }
        }
    }
}

fn wrap_event_payload(event_type: Option<&str>, is_exception: bool, parsed: Value) -> Value {
    match event_type {
        Some(event_type) if !is_exception => {
            let mut wrapped = Map::new();
            wrapped.insert(event_type.to_string(), parsed);
            Value::Object(wrapped)
        }
        _ => parsed,
    }
}

pub(crate) fn handle_event(
    message: &crate::providers::bedrock::eventstream::EventStreamMessage,
    model: &Model,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
    state: &mut BedrockStreamState,
    request_id: Option<&String>,
) -> Result<(), ProviderError> {
    let payload = String::from_utf8_lossy(&message.payload);
    let parsed: Value = serde_json::from_str(payload.trim()).unwrap_or(Value::Null);
    let parsed = wrap_event_payload(
        message.event_type.as_deref(),
        message.exception_type.is_some(),
        parsed,
    );

    if let Some(exception_type) = &message.exception_type {
        let detail = parsed
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no detail");
        return Err(ProviderError::Http(Box::new(
            crate::utils_inner::stream_failure::ProviderHttpError {
                message: bedrock_exception_message(exception_type, detail),
                status: None,
                body: None,
                headers: HashMap::default(),
                request_id: request_id.cloned(),
                sdk_name: Some(exception_type.clone()),
                retry_after_ms: None,
                provider_error_type: None,
            },
        )));
    }

    if let Some(message_start) = parsed.get("messageStart") {
        let role = message_start
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("");
        if role != "assistant" {
            return Err(ProviderError::Message(
                "Unexpected assistant message start but got user message start instead".to_string(),
            ));
        }
        writer.push(AssistantMessageEvent::Start {
            partial: output.clone(),
        });
        return Ok(());
    }

    if let Some(content_block_start) = parsed.get("contentBlockStart") {
        handle_content_block_start(content_block_start, output, writer, state);
        return Ok(());
    }

    if let Some(content_block_delta) = parsed.get("contentBlockDelta") {
        handle_content_block_delta(content_block_delta, model, output, writer, state);
        return Ok(());
    }

    if let Some(content_block_stop) = parsed.get("contentBlockStop") {
        handle_content_block_stop(content_block_stop, output, writer, state);
        return Ok(());
    }

    if let Some(message_stop) = parsed.get("messageStop") {
        let stop_reason = message_stop.get("stopReason").and_then(Value::as_str);
        output.stop_reason = map_stop_reason(stop_reason);
        if output.stop_reason == StopReason::Error {
            output.stop_reason_raw = stop_reason.map(str::to_string);
        }
        return Ok(());
    }

    if let Some(metadata) = parsed.get("metadata") {
        handle_metadata(metadata, model, output, request_id);
        return Ok(());
    }

    Ok(())
}

fn handle_content_block_start(
    event: &Value,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
    state: &mut BedrockStreamState,
) {
    let content_block_index = event
        .get("contentBlockIndex")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let start = event.get("start");

    if let Some(tool_use) = start.and_then(|start| start.get("toolUse")) {
        output.content.push(AssistantContent::ToolCall(ToolCall {
            id: tool_use
                .get("toolUseId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            name: tool_use
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            arguments: Map::default(),
            thought_signature: None,
            rest: Map::default(),
        }));
        let index = output.content.len() - 1;
        state.slots.insert(
            content_block_index,
            BlockSlot::ToolUse {
                index,
                partial_json: StreamingJsonAccumulator::default(),
            },
        );
        writer.push(AssistantMessageEvent::ToolcallStart {
            content_index: index as u64,
            partial: output.clone(),
        });
    }
}

#[allow(clippy::too_many_lines)]
fn handle_content_block_delta(
    event: &Value,
    _model: &Model,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
    state: &mut BedrockStreamState,
) {
    let content_block_index = event
        .get("contentBlockIndex")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let delta = event.get("delta");

    let text = delta
        .and_then(|delta| delta.get("text"))
        .and_then(Value::as_str);
    let tool_input = delta
        .and_then(|delta| delta.get("toolUse"))
        .and_then(|tool_use| tool_use.get("input"))
        .and_then(Value::as_str);
    let reasoning = delta.and_then(|delta| delta.get("reasoningContent"));

    if let Some(text) = text {
        let slot = if let Some(slot) = state.slots.get(&content_block_index) {
            slot
        } else {
            output.content.push(AssistantContent::Text(TextContent {
                text: String::new(),
                text_signature: None,
                rest: Map::default(),
            }));
            let index = output.content.len() - 1;
            state
                .slots
                .insert(content_block_index, BlockSlot::Text { index });
            writer.push(AssistantMessageEvent::TextStart {
                content_index: index as u64,
                partial: output.clone(),
            });
            state
                .slots
                .get(&content_block_index)
                .expect("just inserted")
        };
        let index = match slot {
            BlockSlot::Text { index } => *index,
            _ => return,
        };
        if let AssistantContent::Text(block) = &mut output.content[index] {
            block.text.push_str(text);
        }
        writer.push(AssistantMessageEvent::TextDelta {
            content_index: index as u64,
            delta: text.to_string(),
            partial: output.clone(),
        });
        return;
    }

    if let Some(tool_input) = tool_input {
        if let Some(BlockSlot::ToolUse {
            index,
            partial_json,
        }) = state.slots.get_mut(&content_block_index)
        {
            let index = *index;
            let parsed = partial_json.append(tool_input);
            if let (Some(Value::Object(map)), Some(AssistantContent::ToolCall(block))) =
                (parsed, output.content.get_mut(index))
            {
                block.arguments = map;
            }
            let partial = output.clone();
            writer.push(AssistantMessageEvent::ToolcallDelta {
                content_index: index as u64,
                delta: tool_input.to_string(),
                partial,
            });
        }
        return;
    }

    if let Some(reasoning) = reasoning {
        let slot = if let Some(slot) = state.slots.get(&content_block_index) {
            slot
        } else {
            output
                .content
                .push(AssistantContent::Thinking(ThinkingContent {
                    thinking: String::new(),
                    thinking_signature: Some(String::new()),
                    redacted: None,
                    rest: Map::default(),
                }));
            let index = output.content.len() - 1;
            state
                .slots
                .insert(content_block_index, BlockSlot::Thinking { index });
            writer.push(AssistantMessageEvent::ThinkingStart {
                content_index: index as u64,
                partial: output.clone(),
            });
            state
                .slots
                .get(&content_block_index)
                .expect("just inserted")
        };
        let index = match slot {
            BlockSlot::Thinking { index } => *index,
            _ => return,
        };
        let mut signature_delta = None;
        if let AssistantContent::Thinking(block) = &mut output.content[index] {
            if let Some(text) = reasoning.get("text").and_then(Value::as_str) {
                block.thinking.push_str(text);
            }
            if let Some(signature) = reasoning.get("signature").and_then(Value::as_str) {
                signature_delta = Some(signature.to_string());
                block.thinking_signature =
                    Some(block.thinking_signature.take().unwrap_or_default() + signature);
            }
        }
        if let Some(text) = reasoning.get("text").and_then(Value::as_str) {
            writer.push(AssistantMessageEvent::ThinkingDelta {
                content_index: index as u64,
                delta: text.to_string(),
                partial: output.clone(),
            });
        }
        let _ = signature_delta;
    }
}

fn handle_content_block_stop(
    event: &Value,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
    state: &mut BedrockStreamState,
) {
    let content_block_index = event
        .get("contentBlockIndex")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let Some(slot) = state.slots.remove(&content_block_index) else {
        return;
    };
    match slot {
        BlockSlot::Text { index } => {
            let content = match &output.content[index] {
                AssistantContent::Text(text) => text.text.clone(),
                _ => String::new(),
            };
            writer.push(AssistantMessageEvent::TextEnd {
                content_index: index as u64,
                content,
                partial: output.clone(),
            });
        }
        BlockSlot::Thinking { index } => {
            let content = match &output.content[index] {
                AssistantContent::Thinking(thinking) => thinking.thinking.clone(),
                _ => String::new(),
            };
            writer.push(AssistantMessageEvent::ThinkingEnd {
                content_index: index as u64,
                content,
                partial: output.clone(),
            });
        }
        BlockSlot::ToolUse {
            index,
            partial_json,
        } => {
            let parsed = parse_streaming_json(Some(partial_json.text()));
            let call = if let AssistantContent::ToolCall(block) = &mut output.content[index] {
                if let Value::Object(map) = parsed {
                    block.arguments = map;
                }
                block.clone()
            } else {
                return;
            };
            writer.push(AssistantMessageEvent::ToolcallEnd {
                content_index: index as u64,
                tool_call: call,
                partial: output.clone(),
            });
        }
    }
}

fn handle_metadata(
    event: &Value,
    model: &Model,
    output: &mut AssistantMessage,
    request_id: Option<&String>,
) {
    let _ = request_id;
    if let Some(usage) = event
        .get("usage")
        .filter(|usage| usage_guard::usage_has_any_field(usage, USAGE_FIELDS))
    {
        let input = usage.get("inputTokens").and_then(Value::as_u64).unwrap_or(0);
        let output_tokens = usage.get("outputTokens").and_then(Value::as_u64).unwrap_or(0);
        let cache_read = usage
            .get("cacheReadInputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = usage
            .get("cacheWriteInputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        // Bedrock's fallback sums input+output only; cache counters are not
        // folded into the total. Explicit zero stays a component sum.
        let reported = usage
            .get("totalTokens")
            .and_then(Value::as_u64)
            .filter(|total| *total > 0);
        let total_tokens = usage_guard::reported_total_or_sum(
            reported,
            Some(input),
            Some(output_tokens),
            None,
            None,
        )
        .unwrap_or(0);
        output.usage.input = input;
        output.usage.output = output_tokens;
        output.usage.cache_read = cache_read;
        output.usage.cache_write = cache_write;
        output.usage.total_tokens = total_tokens;
        output.usage.usage_reported = true;
        calculate_cost(model, &mut output.usage, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{zero_model_cost, ModelInput, Usage};
    use serde_json::json;

    #[test]
    fn metadata_usage_total_tokens_explicit_zero_falls_back_to_sum() {
        let model = Model {
            id: "anthropic.claude-fable-5".into(),
            name: "Claude Fable 5".into(),
            api: crate::providers::bedrock::API_BEDROCK_CONVERSE_STREAM.to_string(),
            provider: "bedrock".into(),
            base_url: "https://bedrock-runtime.us-east-1.amazonaws.com".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![ModelInput::Text],
            cost: zero_model_cost(),
            context_window: 200_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };
        let request_id = None;
        let mut output = crate::event_stream::initial_assistant_message(
            crate::providers::bedrock::API_BEDROCK_CONVERSE_STREAM,
            "bedrock",
            &model.id,
        );

        handle_metadata(
            &json!({"usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 0}}),
            &model,
            &mut output,
            request_id.as_ref(),
        );
        assert_eq!(
            output.usage,
            Usage {
                input: 10,
                output: 5,
                total_tokens: 15,
                usage_reported: true,
                ..Usage::default()
            }
        );

        handle_metadata(
            &json!({"usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 99}}),
            &model,
            &mut output,
            request_id.as_ref(),
        );
        assert_eq!(output.usage.total_tokens, 99);

        handle_metadata(
            &json!({"usage": {"inputTokens": 10, "outputTokens": 5}}),
            &model,
            &mut output,
            request_id.as_ref(),
        );
        assert_eq!(output.usage.total_tokens, 15);
    }

    #[test]
    fn an_empty_usage_object_is_no_longer_a_reported_observation() {
        let model = wire_model();
        let mut output = crate::event_stream::initial_assistant_message(
            crate::providers::bedrock::API_BEDROCK_CONVERSE_STREAM,
            "bedrock",
            &model.id,
        );
        handle_metadata(&json!({"usage": {}}), &model, &mut output, None);
        assert!(!output.usage.was_reported(), "no known usage field was present");

        handle_metadata(
            &json!({"usage": {"cacheReadInputTokens": 7}}),
            &model,
            &mut output,
            None,
        );
        assert!(output.usage.was_reported());
        assert_eq!(output.usage.cache_read, 7);
        assert_eq!(output.usage.total_tokens, 0);
    }

    #[test]
    fn shared_guard_and_total_match_the_legacy_bedrock_rules() {
        for raw in [
            json!({}),
            json!({"unrecognized": 7}),
            json!({"totalTokens": 0}),
            json!({"inputTokens": 10, "outputTokens": 5, "totalTokens": 0}),
            json!({"inputTokens": 10, "outputTokens": 5, "cacheReadInputTokens": 4}),
        ] {
            let legacy_guard =
                raw.is_object() && USAGE_FIELDS.iter().any(|field| raw.get(*field).is_some());
            assert_eq!(
                usage_guard::usage_has_any_field(&raw, USAGE_FIELDS),
                legacy_guard,
                "fixture: {raw}"
            );
            let get = |field: &str| raw.get(field).and_then(Value::as_u64).unwrap_or(0);
            let input = get("inputTokens");
            let output = get("outputTokens");
            let reported = get("totalTokens");
            let legacy_total = if reported > 0 {
                reported
            } else {
                input.saturating_add(output)
            };
            let shared_total = usage_guard::reported_total_or_sum(
                (reported > 0).then_some(reported),
                Some(input),
                Some(output),
                None,
                None,
            )
            .unwrap_or(0);
            assert_eq!(shared_total, legacy_total, "fixture: {raw}");
        }
    }

    fn wire_model() -> Model {
        Model {
            id: "us.anthropic.claude-opus-4-6-v1".into(),
            name: "Claude Opus 4.6".into(),
            api: crate::providers::bedrock::API_BEDROCK_CONVERSE_STREAM.to_string(),
            provider: "amazon-bedrock".into(),
            base_url: "https://bedrock-runtime.us-east-1.amazonaws.com".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![ModelInput::Text],
            cost: zero_model_cost(),
            context_window: 200_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        }
    }

    fn run_wire_events(frames: &[(&str, Value)]) -> AssistantMessage {
        let model = wire_model();
        let (writer, _stream) = crate::event_stream::create_assistant_message_event_stream();
        let mut state = BedrockStreamState::new();
        let mut output = crate::event_stream::initial_assistant_message(
            crate::providers::bedrock::API_BEDROCK_CONVERSE_STREAM,
            "amazon-bedrock",
            &model.id,
        );
        for (event_type, body) in frames {
            let message = crate::providers::bedrock::eventstream::EventStreamMessage {
                message_type: Some("event".into()),
                event_type: Some((*event_type).to_string()),
                exception_type: None,
                payload: body.to_string().into_bytes(),
            };
            handle_event(&message, &model, &mut output, &writer, &mut state, None)
                .expect("event handled");
        }
        output
    }

    #[test]
    fn bare_wire_payloads_produce_text_usage_and_stop_reason() {
        let output = run_wire_events(&[
            ("messageStart", json!({"role": "assistant", "p": "abc"})),
            (
                "contentBlockDelta",
                json!({"contentBlockIndex": 0, "delta": {"text": "2 + 2 is "}, "p": "abcdefghijklmnopqrstuvwxyzABC"}),
            ),
            (
                "contentBlockDelta",
                json!({"contentBlockIndex": 0, "delta": {"text": "4."}, "p": "ab"}),
            ),
            (
                "contentBlockStop",
                json!({"contentBlockIndex": 0, "p": "ab"}),
            ),
            ("messageStop", json!({"stopReason": "end_turn", "p": "ab"})),
            (
                "metadata",
                json!({"usage": {"inputTokens": 12, "outputTokens": 7, "totalTokens": 19}, "metrics": {"latencyMs": 300}, "p": "ab"}),
            ),
        ]);
        assert_eq!(
            output.content,
            vec![AssistantContent::Text(TextContent {
                text: "2 + 2 is 4.".into(),
                text_signature: None,
                rest: Map::default(),
            })]
        );
        assert_eq!(
            output.usage,
            Usage {
                input: 12,
                output: 7,
                total_tokens: 19,
                usage_reported: true,
                ..Usage::default()
            }
        );
        assert_eq!(output.stop_reason, StopReason::Stop);
    }

    #[test]
    fn a_metadata_only_wire_stream_still_records_usage() {
        let output = run_wire_events(&[(
            "metadata",
            json!({"usage": {"inputTokens": 3, "outputTokens": 0, "totalTokens": 3, "cacheReadInputTokens": 40}}),
        )]);
        assert_eq!(output.content, Vec::new());
        assert_eq!(
            output.usage,
            Usage {
                input: 3,
                cache_read: 40,
                total_tokens: 3,
                usage_reported: true,
                ..Usage::default()
            }
        );
    }

    #[test]
    fn event_payloads_are_wrapped_and_exception_and_headerless_payloads_pass_through() {
        let bare = json!({"contentBlockIndex": 0, "delta": {"text": "hi"}});
        let wrapped = json!({"contentBlockDelta": bare});
        assert_eq!(
            wrap_event_payload(Some("contentBlockDelta"), false, bare.clone()),
            wrapped
        );
        assert_eq!(
            wrap_event_payload(Some("throttlingException"), true, bare.clone()),
            bare
        );
        assert_eq!(wrap_event_payload(None, false, bare.clone()), bare);
    }
}
