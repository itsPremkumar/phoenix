#![allow(clippy::large_enum_variant, clippy::result_large_err)]

// Shared type/model vocabulary now lives in `phoenix-ai-types`.
pub use phoenix_ai_types::cache_pricing;
pub use phoenix_ai_types::env_api_keys;
pub use phoenix_ai_types::event_stream;
pub use phoenix_ai_types::models;
pub use phoenix_ai_types::models_generated;
pub use phoenix_ai_types::types;

// Provider implementations and the registry now live in `phoenix-ai-providers`.
pub use phoenix_ai_providers::providers;

// OAuth flows now live in `phoenix-ai-oauth`.
pub use phoenix_ai_oauth::oauth;

// Internal utilities now live in `phoenix-ai-utils`.
pub use phoenix_ai_utils::utils;
pub use phoenix_ai_utils::utils_inner;

pub mod registry;
mod stream;

#[cfg(test)]
mod phoenix_inference_differential_test;

pub use event_stream::{AssistantMessageEventExt, AssistantMessageEventStream};
pub use phoenix_provider_types::formats;
pub use providers::faux;

pub mod codex_debug {
    pub use crate::providers::openai_codex_responses::session::{
        close_websocket_sessions, get_debug_stats as get_websocket_debug_stats,
        reset_debug_stats as reset_websocket_debug_stats, WebSocketDebugStats,
    };
}
pub use providers::simple_options::{default_request_max_tokens, effective_request_max_tokens};
pub use registry::{Provider, ProviderRegistry};
pub use stream::{complete, complete_simple, stream, stream_simple};

pub use utils::json_parse::{
    parse_json_with_repair, parse_partial_json, parse_streaming_json, StreamingJsonAccumulator,
};
pub use utils::overflow::is_context_overflow;
pub use utils::stream_failure::{
    classify_stream_failure, format_stream_failure_message, stream_failure_from_stop_reason,
    ProviderError, StreamFailureError, StreamFailureInfo, StreamFailureKind,
};
pub use cache_pricing::{
    get_anthropic_cache_costs, get_anthropic_cache_write_cost,
    has_standard_anthropic_cache_pricing, AnthropicCacheCreationUsage,
};
