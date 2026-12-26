use crate::event_stream::{AssistantMessageEvent, AssistantMessageEventWriter};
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
mod opencode_headers;
pub mod simple_options;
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

/// Emits the terminal event for a provider stream and closes the writer.
pub(crate) fn finish_assistant_stream(
    model: &Model,
    mut output: AssistantMessage,
    result: Result<(), ProviderError>,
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
