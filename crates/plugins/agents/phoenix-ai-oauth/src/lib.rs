#![forbid(unsafe_code)]
//! `oauth` extracted from `phoenix-agent-ai`.
//! The parent re-exports it under the historical `oauth` path.

pub use phoenix_ai_types::models_generated;
pub use phoenix_ai_utils::utils_inner;

pub mod oauth;
