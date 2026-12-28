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
pub(crate) use phoenix_ai_providers::stream::clamp_output_budget;

use std::sync::Arc;

use crate::canonical_bridge;
use crate::event_stream::AssistantMessageEventStream;
use crate::registry::{ensure_builtins, get_api_provider};
use crate::types::{AssistantMessage, Context, Model, SimpleStreamOptions, StreamOptions};
use crate::utils_inner::ProviderError;

fn resolve_provider(api: &str) -> Result<Arc<dyn crate::registry::Provider>, ProviderError> {
    ensure_builtins();
    get_api_provider(api)
        .ok_or_else(|| ProviderError::Message(format!("No API provider registered for api: {api}")))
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
    Ok(canonical_bridge::upgrade_stream(stream(
        model, context, options,
    )?))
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
    use super::{clamp_output_budget, resolve_provider};
    use crate::types::{Context, Model, StreamOptions};
    use crate::utils_inner::ProviderError;
    use serde_json::json;

    #[test]
    fn resolve_provider_rejects_unknown_api() -> Result<(), String> {
        match resolve_provider("unknown-phoenix-api") {
            Ok(_) => Err("expected error for unregistered API".to_string()),
            Err(ProviderError::Message(msg)) if msg.contains("unknown-phoenix-api") => Ok(()),
            Err(other) => Err(format!("unexpected error: {other:?}")),
        }
    }

    #[test]
    fn clamp_output_budget_reexport_smoke_check() -> Result<(), String> {
        let model: Model = serde_json::from_value(json!({
            "id": "smoke",
            "name": "smoke",
            "api": "openai-completions",
            "provider": "smoke-provider",
            "baseUrl": "http://127.0.0.1",
            "reasoning": false,
            "input": ["text"],
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
            "contextWindow": 1_000,
            "maxTokens": 4_000
        }))
        .map_err(|err| err.to_string())?;
        let context = Context {
            system_prompt: Some("a".repeat(3_600)),
            messages: Vec::new(),
            tools: None,
        };
        let mut options = StreamOptions {
            max_tokens: Some(400),
            ..Default::default()
        };
        clamp_output_budget(&model, &context, Some(&mut options));
        assert_eq!(options.max_tokens, Some(100));
        Ok(())
    }
}
