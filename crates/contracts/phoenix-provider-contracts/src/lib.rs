#![forbid(unsafe_code)]
//! Shared contracts extracted from phoenix-provider-types.

pub mod base;
pub mod cache_semantics;
pub mod canonical;
pub mod context_limit;
pub mod conversation;
pub mod documents;
pub mod errors;
pub mod phoenix_mode;
pub mod images;
pub mod json;
pub mod maybe_send;
pub mod mcp_utils;
pub mod model;
pub mod permission;
pub mod request_log;
pub mod retry;
pub mod thinking;
pub mod utils;

pub mod model_helpers;

// Additive W2 provider contracts (no existing type or field changes).
pub mod cost;
pub mod events;
pub mod usage_marker;
