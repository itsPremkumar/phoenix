//! Pure output-sanitization primitives, re-exported from the
//! workspace-canonical [`phoenix_sanitization::sanitize`].
//!
//! This module used to vendor the sanitizer verbatim ("vendored from the
//! upstream sanitize crate, minus its ICU-backed hidden-character helpers …
//! to keep `phoenix-notify` dependency-light"); the copy is retired — the
//! canonical crate owns the algorithms, ordering, and byte-for-byte results,
//! and this facade keeps every name this crate exposes stable so callers
//! (and this crate's own `crate::sanitize::` paths) are unchanged. The
//! canonical module additionally exposes the ICU-backed hidden-character
//! helpers and `is_internal_role`, which no call site here reaches. The
//! vendored tests moved with the implementation into the canonical crate.

pub use phoenix_sanitization::sanitize::{
    contains_secret, inline_text, is_sensitive_key, is_sensitive_key_name, normalize_key,
    redact_json, redact_url_for_display, sanitize_stream_chunk, sanitize_text,
    strip_ansi_into, strip_ansi_keep_sgr_into, utf8_seq_len,
};
