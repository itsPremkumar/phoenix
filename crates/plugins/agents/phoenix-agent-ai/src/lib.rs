#![forbid(unsafe_code)]
// The facade returns `Result<_, ProviderError>` from its stream entry points;
// `ProviderError` is owned by `phoenix-ai-utils`, and boxing it here would
// change this crate's public API for every caller. The wire-shape enums that
// originally motivated `large_enum_variant` now live in `phoenix-ai-types`, so
// that lint no longer applies here.
#![allow(clippy::result_large_err)]

// Deprecation notes (W3, master plan §8.3): the legacy re-exports below remain
// the default A-stack compatibility facade. Canonical homes are:
//   - `phoenix_provider_contracts::events`      (assistant message events)
//   - `phoenix_provider_contracts::usage_marker` (usage presence / totals)
//   - `phoenix_provider_contracts::cost`         (cost math)
// They are re-exported additively below as `canonical_events`,
// `canonical_usage_marker` and `canonical_cost`; the legacy paths keep their
// existing behavior, so no caller is forced to migrate.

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

// W3 additive bridge to the canonical provider contracts. The legacy paths
// below remain the default; see `canonical_bridge` for the deprecation note.
pub mod canonical_bridge;
// Deprecated W3 bridge; canonical home is `phoenix-model-providers::oauth`.
pub mod oauth_token_bridge;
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
pub use stream::{
    complete, complete_canonical, complete_simple, stream, stream_canonical, stream_simple,
};

// Canonical W3 surfaces (additive re-exports; legacy events/usage stay default).
pub use canonical_bridge::{
    event_from_canonical, event_to_canonical, message_from_canonical, message_to_canonical,
    upgrade_stream, usage_from_canonical, usage_to_canonical,
};
pub use oauth_token_bridge::{
    validate_token_response, TokenFieldError, TokenFieldOptions, ValidatedTokenFields,
};
pub use phoenix_provider_contracts::{
    cost as canonical_cost, events as canonical_events, usage_marker as canonical_usage_marker,
};

pub use utils::json_parse::{
    parse_json_with_repair, parse_partial_json, parse_streaming_json, StreamingJsonAccumulator,
};
pub use utils::overflow::is_context_overflow;
pub use utils::stream_failure::{
    classify_stream_failure, format_stream_failure_message, stream_failure_from_stop_reason,
    ProviderError, StreamFailureError, StreamFailureInfo, StreamFailureKind,
};
// Deprecated facade for cost math; canonical path is
// `phoenix_provider_contracts::cost::{get_anthropic_cache_costs,
// get_anthropic_cache_write_cost, has_standard_anthropic_cache_pricing,
// AnthropicCacheCreationUsage}`.
pub use cache_pricing::{
    get_anthropic_cache_costs, get_anthropic_cache_write_cost,
    has_standard_anthropic_cache_pricing, AnthropicCacheCreationUsage,
};
