//! Message formats extracted from phoenix-provider-types.
//! Foundation modules are re-exported so existing `crate::X::` paths resolve.

pub use phoenix_provider_contracts::base;
pub use phoenix_provider_contracts::cache_semantics;
pub use phoenix_provider_contracts::canonical;
pub use phoenix_provider_contracts::context_limit;
pub use phoenix_provider_contracts::conversation;
pub use phoenix_provider_contracts::documents;
pub use phoenix_provider_contracts::errors;
// Deprecated Goose-named module path, kept as a compatibility alias.
pub use phoenix_provider_contracts::goose_mode;
// Phoenix-named module path for new code.
pub use phoenix_provider_contracts::goose_mode as phoenix_mode;
pub use phoenix_provider_contracts::goose_mode::PhoenixMode;
pub use phoenix_provider_contracts::images;
pub use phoenix_provider_contracts::json;
pub use phoenix_provider_contracts::maybe_send;
pub use phoenix_provider_contracts::model;
pub use phoenix_provider_contracts::mcp_utils;
pub use phoenix_provider_contracts::permission;
pub use phoenix_provider_contracts::request_log;
pub use phoenix_provider_contracts::retry;
pub use phoenix_provider_contracts::thinking;
pub use phoenix_provider_contracts::utils;
pub use phoenix_provider_contracts::model_helpers;

pub mod formats;
pub use formats::*;
