//! Shared timestamp helpers (W3 dedup): crates previously carried private
//! copies of these one-liners.

/// Full-precision RFC3339 timestamp for the current instant.
#[must_use]
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}
