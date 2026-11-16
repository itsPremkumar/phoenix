pub mod auth;
pub mod credentials;
pub mod sessions;

pub use auth::{authenticate_worker, parse_bearer, AuthenticatedWorker};
pub use credentials::IdentityService;

pub(crate) fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => (dt + chrono::Duration::seconds(secs as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        Err(_) => now.to_string(),
    }
}

pub(crate) fn diff_secs_rfc3339(a: &str, b: &str) -> Option<i64> {
    let pa = chrono::DateTime::parse_from_rfc3339(a).ok()?;
    let pb = chrono::DateTime::parse_from_rfc3339(b).ok()?;
    Some((pa - pb).num_seconds())
}
