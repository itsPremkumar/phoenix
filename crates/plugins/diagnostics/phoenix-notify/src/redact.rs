//! Pure secret-redaction primitives, re-exported from the workspace-canonical
//! [`phoenix_sanitization::redact`].
//!
//! This module used to vendor the redactor verbatim ("vendored verbatim from
//! the upstream sanitize crate"); the copy is retired — the canonical crate
//! owns the algorithm, ordering, sensitive-key vocabulary, and byte-for-byte
//! results, and this facade keeps every name this crate exposes stable so
//! callers (and this crate's own `crate::redact::` paths) are unchanged. The
//! vendored tests moved with the implementation into the canonical crate.

pub use phoenix_sanitization::redact::{
    normalize_sensitive_key, redact_json_model_bound_secrets, redact_json_secrets,
    redact_model_bound_secrets, redact_secrets, redact_secrets_with, RedactionPolicy,
};
