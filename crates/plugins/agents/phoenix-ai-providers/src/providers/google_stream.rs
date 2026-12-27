//! Legacy A-stack Google stream parser.
//!
//! DEPRECATED (W3, master plan §8.3): usage presence/total decisions go through
//! `crate::providers::usage_guard`, a thin adapter over the canonical
//! `phoenix_provider_contracts::usage_marker` helpers; canonical event/usage
//! types live in `phoenix_provider_contracts::{events, usage_marker}`.

use serde_json::{Map, Value};

use crate::event_stream::{AssistantMessageEvent, AssistantMessageEventWriter};
use crate::models::calculate_cost;
use crate::providers::google_shared::{
    is_thinking_part, map_google_stop_reason, retain_thought_signature,
};
use crate::providers::usage_guard;
use crate::types::{
    done_reason, error_reason, AssistantContent, AssistantMessage, Model, StopReason,
    StreamOptions, TextContent, ThinkingContent, ToolCall, Usage, UsageCost,
};
use crate::utils_inner::diagnostics::now_ms;
use crate::utils_inner::http::{send, HttpResponse, RequestOptions};
use crate::utils_inner::json_parse::parse_json_with_repair;
use crate::utils_inner::sse::SseDecoder;
use crate::utils_inner::stream_failure::{
    format_stream_failure_message, record_stream_failure, stream_failure_from_stop_reason,
    ProviderError,
};

#[derive(Debug)]
pub struct GoogleStreamState {
    current_kind: Option<&'static str>,
    tool_call_counter: u64,
}

fn content_index_u64(index: usize) -> u64 {
    u64::try_from(index).unwrap_or(u64::MAX)
}

impl GoogleStreamState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            current_kind: None,
            tool_call_counter: 0,
        }
    }

    fn close_current_block(
        &mut self,
        output: &AssistantMessage,
        writer: &AssistantMessageEventWriter,
    ) {
        let Some(kind) = self.current_kind.take() else {
            return;
        };
        let Some(index) = output.content.len().checked_sub(1) else {
            return;
        };
        match kind {
            "text" => writer.push(AssistantMessageEvent::TextEnd {
                content_index: content_index_u64(index),
                content: match output.content.get(index) {
                    Some(AssistantContent::Text(text)) => text.text.clone(),
                    _ => String::new(),
                },
                partial: output.clone(),
            }),
            _ => writer.push(AssistantMessageEvent::ThinkingEnd {
                content_index: content_index_u64(index),
                content: match output.content.get(index) {
                    Some(AssistantContent::Thinking(thinking)) => thinking.thinking.clone(),
                    _ => String::new(),
                },
                partial: output.clone(),
            }),
        }
    }

    /// Handles one parsed Google stream chunk.
    ///
    /// # Errors
    ///
    /// Returns an error when the chunk reports an unrecognized finish reason.
    #[allow(clippy::too_many_lines)]
    pub fn handle_chunk(
        &mut self,
        chunk: &Value,
        model: &Model,
        output: &mut AssistantMessage,
        writer: &AssistantMessageEventWriter,
    ) -> Result<(), String> {
        use AssistantMessageEvent;
        if output.response_id.is_none() {
            if let Some(id) = chunk.get("responseId").and_then(|value| value.as_str()) {
                output.response_id = Some(id.to_string());
            }
        }
        let candidate = chunk
            .get("candidates")
            .and_then(|value| value.as_array())
            .and_then(|candidates| candidates.first())
            .cloned();

        if let Some(candidate) = &candidate {
            if let Some(parts) = candidate
                .get("content")
                .and_then(|content| content.get("parts"))
                .and_then(|value| value.as_array())
            {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(|value| value.as_str()) {
                        let is_thinking = is_thinking_part(part);
                        let matches_kind = match &self.current_kind {
                            Some(kind) => {
                                (is_thinking && *kind == "thinking")
                                    || (!is_thinking && *kind == "text")
                            }
                            None => false,
                        };
                        if !matches_kind {
                            self.close_current_block(output, writer);
                            if is_thinking {
                                output
                                    .content
                                    .push(AssistantContent::Thinking(ThinkingContent {
                                        thinking: String::new(),
                                        thinking_signature: None,
                                        redacted: None,
                                        rest: Map::default(),
                                    }));
                                self.current_kind = Some("thinking");
                                writer.push(AssistantMessageEvent::ThinkingStart {
                                    content_index: content_index_u64(
                                        output.content.len().saturating_sub(1),
                                    ),
                                    partial: output.clone(),
                                });
                            } else {
                                output.content.push(AssistantContent::Text(TextContent {
                                    text: String::new(),
                                    text_signature: None,
                                    rest: Map::default(),
                                }));
                                self.current_kind = Some("text");
                                writer.push(AssistantMessageEvent::TextStart {
                                    content_index: content_index_u64(
                                        output.content.len().saturating_sub(1),
                                    ),
                                    partial: output.clone(),
                                });
                            }
                        }
                        let index = output.content.len().saturating_sub(1);
                        let signature = part
                            .get("thoughtSignature")
                            .and_then(|value| value.as_str());
                        if is_thinking {
                            if let Some(AssistantContent::Thinking(thinking)) =
                                output.content.get_mut(index)
                            {
                                thinking.thinking.push_str(text);
                                thinking.thinking_signature = retain_thought_signature(
                                    thinking.thinking_signature.as_deref(),
                                    signature,
                                );
                            }
                            writer.push(AssistantMessageEvent::ThinkingDelta {
                                content_index: content_index_u64(index),
                                delta: text.to_string(),
                                partial: output.clone(),
                            });
                        } else {
                            if let Some(AssistantContent::Text(text_block)) =
                                output.content.get_mut(index)
                            {
                                text_block.text.push_str(text);
                                text_block.text_signature = retain_thought_signature(
                                    text_block.text_signature.as_deref(),
                                    signature,
                                );
                            }
                            writer.push(AssistantMessageEvent::TextDelta {
                                content_index: content_index_u64(index),
                                delta: text.to_string(),
                                partial: output.clone(),
                            });
                        }
                    }

                    if part.get("functionCall").is_some() {
                        self.close_current_block(output, writer);
                        let function_call =
                            part.get("functionCall").cloned().unwrap_or(Value::Null);
                        let provided_id = function_call.get("id").and_then(|value| value.as_str());
                        let needs_new_id = match provided_id {
                            None => true,
                            Some(id) => output.content.iter().any(|block| {
                                matches!(block, AssistantContent::ToolCall(tool_call) if tool_call.id == id)
                            }),
                        };
                        let tool_call_id = if needs_new_id {
                            self.tool_call_counter += 1;
                            format!(
                                "{}_{}_{}",
                                function_call
                                    .get("name")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or_default(),
                                now_ms(),
                                self.tool_call_counter
                            )
                        } else {
                            provided_id.unwrap_or_default().to_string()
                        };

                        let tool_call = ToolCall {
                            id: tool_call_id,
                            name: function_call
                                .get("name")
                                .and_then(|value| value.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            arguments: function_call
                                .get("args")
                                .and_then(|value| value.as_object())
                                .cloned()
                                .unwrap_or_default(),
                            thought_signature: part
                                .get("thoughtSignature")
                                .and_then(|value| value.as_str())
                                .map(ToString::to_string),
                            rest: Map::default(),
                        };

                        let arguments_json = Value::Object(tool_call.arguments.clone()).to_string();
                        output
                            .content
                            .push(AssistantContent::ToolCall(tool_call.clone()));
                        let index = content_index_u64(output.content.len().saturating_sub(1));
                        writer.push(AssistantMessageEvent::ToolcallStart {
                            content_index: index,
                            partial: output.clone(),
                        });
                        writer.push(AssistantMessageEvent::ToolcallDelta {
                            content_index: index,
                            delta: arguments_json,
                            partial: output.clone(),
                        });
                        writer.push(AssistantMessageEvent::ToolcallEnd {
                            content_index: index,
                            tool_call,
                            partial: output.clone(),
                        });
                    }
                }
            }

            if let Some(finish_reason) = candidate
                .get("finishReason")
                .and_then(|value| value.as_str())
            {
                output.stop_reason = map_google_stop_reason(finish_reason)?;
                let has_tool_call = output
                    .content
                    .iter()
                    .any(|block| matches!(block, AssistantContent::ToolCall(_)));
                if has_tool_call {
                    output.stop_reason = StopReason::ToolUse;
                }
                if output.stop_reason == StopReason::Error {
                    output.stop_reason_raw = Some(finish_reason.to_string());
                }
            }
        }

        if let Some(usage_metadata) = chunk.get("usageMetadata").filter(|usage| {
            usage_guard::usage_has_any_field(
                usage,
                &[
                    "promptTokenCount",
                    "candidatesTokenCount",
                    "thoughtsTokenCount",
                    "totalTokenCount",
                ],
            )
        }) {
            let get = |field: &str| {
                usage_metadata
                    .get(field)
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            };
            let prompt_tokens = get("promptTokenCount");
            let cached_tokens = get("cachedContentTokenCount");
            let input = prompt_tokens.saturating_sub(cached_tokens);
            let output_tokens =
                get("candidatesTokenCount").saturating_add(get("thoughtsTokenCount"));
            // A usage object that omits totalTokenCount (or reports an explicit
            // zero) must not turn a billed response into a measured zero-token
            // response; the canonical helper sums the fully observed parts.
            let reported_total = get("totalTokenCount");
            let total_tokens = usage_guard::reported_total_or_sum(
                (reported_total > 0).then_some(reported_total),
                Some(input),
                Some(output_tokens),
                Some(cached_tokens),
                Some(0),
            )
            .unwrap_or(0);
            output.usage = Usage {
                input,
                output: output_tokens,
                cache_read: cached_tokens,
                cache_write: 0,
                total_tokens,
                cost: UsageCost::default(),
                usage_reported: true,
            };
            calculate_cost(model, &mut output.usage, None);
        }

        Ok(())
    }

    pub fn finish(&mut self, output: &AssistantMessage, writer: &AssistantMessageEventWriter) {
        self.close_current_block(output, writer);
    }
}

impl Default for GoogleStreamState {
    fn default() -> Self {
        Self::new()
    }
}

#[must_use]
pub(crate) fn initial_google_message(model: &Model, api: &str) -> AssistantMessage {
    AssistantMessage {
        content: Vec::new(),
        api: api.to_string(),
        provider: model.provider.clone(),
        model: model.id.clone(),
        response_model: None,
        response_id: None,
        diagnostics: None,
        usage: Usage::default(),
        stop_reason: StopReason::Stop,
        stop_reason_raw: None,
        error_message: None,
        timestamp: now_ms(),
        rest: Map::default(),
    }
}

pub(crate) fn finalize_google_stream_result(
    result: Result<(), ProviderError>,
    model: &Model,
    mut output: AssistantMessage,
    writer: &AssistantMessageEventWriter,
) {
    match result {
        Ok(()) => {
            writer.push(AssistantMessageEvent::Done {
                reason: done_reason(output.stop_reason),
                message: output,
            });
            writer.end(None);
        }
        Err(error) => {
            output.stop_reason = if error == ProviderError::Aborted {
                StopReason::Aborted
            } else {
                StopReason::Error
            };
            output.error_message = Some(format_stream_failure_message(&error));
            record_stream_failure(
                (&model.provider, &model.id, &model.api),
                &mut output,
                &error,
            );
            writer.push(AssistantMessageEvent::Error {
                reason: error_reason(output.stop_reason),
                error: output.clone(),
            });
            writer.end(Some(output));
        }
    }
}

pub(crate) async fn send_google_generate_content_request(
    url: String,
    headers: Vec<(String, String)>,
    params: &Value,
    base: &StreamOptions,
    model: &Model,
) -> Result<HttpResponse, ProviderError> {
    let mut response: HttpResponse = send(RequestOptions {
        method: reqwest::Method::POST,
        url,
        headers,
        body: Some(params.to_string()),
        signal: base.signal.clone(),
        timeout_ms: base.timeout_ms,
        connection: crate::utils_inner::stream_failure::ConnectionErrorProfile::RawFetch,
        transport: crate::utils_inner::http::Transport::Http1,
    })
    .await?;

    if let Some(on_response) = &base.on_response {
        on_response(
            crate::types::ProviderResponse {
                status: response.status,
                headers: response.headers.clone().into_iter().collect(),
            },
            model,
        );
    }

    if response.status >= 400 {
        let body = response.read_all_text().await?;
        let mut error =
            ProviderError::from_http_status_body(response.status, &body, response.headers.clone());
        if let ProviderError::Http(http) = &mut error {
            http.sdk_name = Some("ApiError".to_string());
            http.body = None;
            http.request_id = None;
        }
        return Err(error);
    }

    Ok(response)
}

pub(crate) async fn consume_google_generate_content_sse(
    mut response: HttpResponse,
    model: &Model,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
    chunk_label: &str,
    base: &StreamOptions,
) -> Result<(), ProviderError> {
    writer.push(AssistantMessageEvent::Start {
        partial: output.clone(),
    });

    let mut state = GoogleStreamState::new();
    let mut decoder = SseDecoder::new();
    loop {
        let Some(chunk) = response.next_text().await? else {
            break;
        };
        for sse in decoder.push_text(&chunk) {
            if sse.data.trim().is_empty() {
                continue;
            }
            let parsed = parse_json_with_repair(&sse.data).map_err(|error| {
                ProviderError::Message(format!("Could not parse {chunk_label} SSE chunk: {error}"))
            })?;
            state
                .handle_chunk(&parsed, model, output, writer)
                .map_err(ProviderError::Message)?;
        }
    }
    for sse in decoder.finish() {
        if sse.data.trim().is_empty() {
            continue;
        }
        let parsed = parse_json_with_repair(&sse.data).map_err(|error| {
            ProviderError::Message(format!("Could not parse {chunk_label} SSE chunk: {error}"))
        })?;
        state
            .handle_chunk(&parsed, model, output, writer)
            .map_err(ProviderError::Message)?;
    }
    state.finish(output, writer);

    if base
        .signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        return Err(ProviderError::Aborted);
    }
    if matches!(output.stop_reason, StopReason::Aborted | StopReason::Error) {
        return Err(ProviderError::StreamFailure(
            stream_failure_from_stop_reason(output.stop_reason_raw.as_deref(), None),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod usage_equivalence_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_total_matches_the_legacy_reported_or_sum_expression() {
        for raw in [
            json!({"promptTokenCount": 10, "candidatesTokenCount": 5}),
            json!({"promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 0}),
            json!({"promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 99}),
            json!({"totalTokenCount": 0}),
        ] {
            let get = |field: &str| raw.get(field).and_then(Value::as_u64).unwrap_or(0);
            let cached = get("cachedContentTokenCount");
            let input = get("promptTokenCount").saturating_sub(cached);
            let output = get("candidatesTokenCount").saturating_add(get("thoughtsTokenCount"));
            let reported = get("totalTokenCount");
            let legacy = if reported > 0 {
                reported
            } else {
                input.saturating_add(output).saturating_add(cached)
            };
            let shared = usage_guard::reported_total_or_sum(
                (reported > 0).then_some(reported),
                Some(input),
                Some(output),
                Some(cached),
                Some(0),
            )
            .unwrap_or(0);
            assert_eq!(shared, legacy, "fixture: {raw}");
        }
    }

    #[test]
    fn shared_guard_keeps_the_google_field_list() {
        let fields = [
            "promptTokenCount",
            "candidatesTokenCount",
            "thoughtsTokenCount",
            "totalTokenCount",
        ];
        for raw in [
            json!({}),
            json!({"unexpected": 1}),
            json!({"totalTokenCount": 0}),
        ] {
            let legacy = raw.is_object() && fields.iter().any(|field| raw.get(*field).is_some());
            assert_eq!(
                usage_guard::usage_has_any_field(&raw, &fields),
                legacy,
                "{raw}"
            );
        }
    }
}
