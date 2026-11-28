//! Deprecated compatibility bridge (W3, master plan §8.3).
//!
//! The canonical home is now `phoenix_ai_types::oauth_token_fields`, shared by
//! both `phoenix-agent-ai` and `phoenix-ai-oauth` so the extraction rule lives
//! above the `agent-ai -> ai-oauth` dependency cycle. This module only
//! re-exports the helper; all legacy paths keep compiling unchanged.

pub use phoenix_ai_types::oauth_token_fields::{
    validate_token_response, TokenFieldError, TokenFieldOptions, ValidatedTokenFields,
};
