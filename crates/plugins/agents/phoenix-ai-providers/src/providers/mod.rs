use std::collections::HashMap;

use crate::event_stream::{
    create_assistant_message_event_stream, initial_assistant_message, AssistantMessageEvent,
    AssistantMessageEventStream, AssistantMessageEventWriter,
};
use crate::types::{
    done_reason, error_reason, AssistantMessage, CacheRetention, Model, StopReason,
};
use crate::utils_inner::stream_failure::{
    format_stream_failure_message, record_stream_failure, ProviderError,
};

pub mod anthropic;
pub mod azure_openai_responses;
pub mod bedrock;
pub mod faux;
pub mod google;
pub mod google_shared;
pub mod google_stream;
pub mod google_vertex;
pub mod mistral;
pub mod openai_codex_responses;
pub mod openai_completions;
pub mod openai_responses;
pub mod openai_responses_hooks;
pub mod openai_responses_shared;
pub mod openai_responses_stream;
mod openai_shared;
mod opencode_headers;
pub mod simple_options;
#[cfg(test)]
mod stream_test_support;
pub mod transform_messages;
// Deprecated legacy bridge: canonical home is
// `phoenix_provider_contracts::usage_marker` (W3, master plan §8.3).
pub mod usage_guard;

/// Resolves the effective cache retention: an explicit request wins, then the
/// `PI_CACHE_RETENTION=long` environment opt-in, then the short default.
pub(crate) fn resolve_cache_retention(cache_retention: Option<CacheRetention>) -> CacheRetention {
    if let Some(retention) = cache_retention {
        return retention;
    }
    if std::env::var("PI_CACHE_RETENTION").as_deref() == Ok("long") {
        return CacheRetention::Long;
    }
    CacheRetention::Short
}

/// Apply ordered request-header overrides using case-insensitive names.
pub(crate) fn merge_header_overrides<'a>(
    headers: &mut Vec<(String, String)>,
    overrides: impl IntoIterator<Item = (&'a str, &'a str)>,
) {
    for (name, value) in overrides {
        headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        headers.push((name.to_string(), value.to_string()));
    }
}

pub(crate) fn merge_optional_header_overrides(
    headers: &mut Vec<(String, String)>,
    options_headers: Option<&HashMap<String, String>>,
) {
    if let Some(options_headers) = options_headers {
        merge_header_overrides(
            headers,
            options_headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        );
    }
}

pub(crate) fn missing_api_key_stream(model: &Model, api: &str) -> AssistantMessageEventStream {
    let (writer, reader) = create_assistant_message_event_stream();
    let mut message = initial_assistant_message(api, &model.provider, &model.id);
    message.stop_reason = StopReason::Error;
    message.error_message = Some(format!("No API key for provider: {}", model.provider));
    writer.push(AssistantMessageEvent::Error {
        reason: crate::types::ErrorStopReason::Error,
        error: message.clone(),
    });
    writer.end(Some(message));
    reader
}

/// Emits the terminal event for a provider stream and closes the writer.
pub(crate) fn finish_assistant_stream(
    model: &Model,
    output: AssistantMessage,
    result: Result<(), ProviderError>,
    writer: &AssistantMessageEventWriter,
) {
    finish_assistant_stream_with_error_message(
        model,
        output,
        result,
        writer,
        format_stream_failure_message,
    );
}

pub(crate) fn finish_assistant_stream_with_provider_error(
    model: &Model,
    output: AssistantMessage,
    result: Result<(), ProviderError>,
    writer: &AssistantMessageEventWriter,
) {
    finish_assistant_stream_with_error_message(model, output, result, writer, |error| {
        error.to_string()
    });
}

fn finish_assistant_stream_with_error_message(
    model: &Model,
    mut output: AssistantMessage,
    result: Result<(), ProviderError>,
    writer: &AssistantMessageEventWriter,
    error_message: impl FnOnce(&ProviderError) -> String,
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
            output.error_message = Some(error_message(&error));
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

#[cfg(test)]
mod tests {
    use super::missing_api_key_stream;
    use crate::types::{zero_model_cost, Model, ModelInput, StopReason};

    #[tokio::test]
    async fn missing_key_stream_preserves_api_identity_and_error() {
        let model = Model {
            id: "model-id".into(),
            name: "Model".into(),
            api: "provider-api".into(),
            provider: "provider-id".into(),
            base_url: "https://example.invalid".into(),
            reasoning: false,
            thinking_level_map: None,
            input: vec![ModelInput::Text],
            cost: zero_model_cost(),
            context_window: 128_000,
            max_tokens: 16_000,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };

        let message = missing_api_key_stream(&model, "selected-api")
            .result()
            .await;

        assert_eq!(message.api, "selected-api");
        assert_eq!(message.stop_reason, StopReason::Error);
        assert_eq!(
            message.error_message.as_deref(),
            Some("No API key for provider: provider-id")
        );
    }
}
