//! Worker identity for the Phoenix swarm.
//!
//! This module owns three concerns that together let a swarm distinguish a real,
//! currently-authorized worker from a forged or zombie one:
//!
//! * **Credentials** ([`credentials`]) — short-lived, scoped, rotatable bearer tokens.
//!   Only the HMAC of a token is persisted, so a store dump never leaks a usable token.
//! * **Sessions** ([`sessions`]) — registration, heartbeats, fencing-token bumps on
//!   reconnect, and staleness sweep. The fencing token is what makes late writes from a
//!   superseded worker rejectable.
//! * **Request authentication** ([`auth`]) — extracting a bearer token from an HTTP
//!   header and resolving it to a trusted [`WorkerSession`] that handlers use instead of
//!   trusting a `worker_id` in a request body.
//!
//! All state changes are durable: every transition appends a [`SwarmEvent`] through the
//! [`SwarmStore`] so the operator stream and replay log stay consistent.

pub mod auth;
pub mod credentials;
pub mod sessions;

pub use auth::{authenticate_worker, parse_bearer, AuthenticatedWorker};
pub use credentials::IdentityService;

// ---------------------------------------------------------------------------
// Time helpers (internal)
//
// These mirror the formatting used by the storage backend's `add_secs_rfc3339`
// (`chrono::SecondsFormat::Secs` + `Z`) so that the lexical `now < expires_at`
// comparison in `Credential::is_usable` remains correct.
// ---------------------------------------------------------------------------

/// Add `secs` seconds to an RFC3339 timestamp, returning RFC3339 (Secs precision).
pub(crate) fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => (dt + chrono::Duration::seconds(secs as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        Err(_) => now.to_string(),
    }
}

/// Signed seconds between `a` and `b` (`a - b`), or `None` if either is malformed.
pub(crate) fn diff_secs_rfc3339(a: &str, b: &str) -> Option<i64> {
    let pa = chrono::DateTime::parse_from_rfc3339(a).ok()?;
    let pb = chrono::DateTime::parse_from_rfc3339(b).ok()?;
    Some((pa - pb).num_seconds())
}
