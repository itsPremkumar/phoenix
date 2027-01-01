//! Compatibility helpers used by the extracted execution family.
//! They used to be private helpers of other route families in phoenix-api.

// Canonical implementation lives in phoenix-security::credentials; the
// former copies were byte-identical and moved verbatim. The module path is
// preserved so every call site is unchanged.
pub use phoenix_security::credentials::{decrypt_channel_secret, encrypt_channel_secret};

// Canonical implementation lives in phoenix-api-kernel::model_support; the
// former copies were byte-identical and moved verbatim. The module path is
// preserved so every call site is unchanged.
pub use phoenix_api_kernel::model_support::consolidation_service;
