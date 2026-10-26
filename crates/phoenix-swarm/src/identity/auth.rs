//! Request authentication for worker endpoints.
//!
//! Workers authenticate with the bearer token returned at credential issuance. We never
//! trust a `worker_id` carried in a request body: instead we verify the token, resolve it
//! to a live [`WorkerSession`], and hand *that* to the handler. A forged or missing token
//! means no session, so a caller cannot impersonate another worker simply by naming it.

use crate::error::{Result, SwarmError};
use crate::types::*;

use super::credentials::IdentityService;

/// Extract a bearer token from an `Authorization` header value.
///
/// Accepts `Bearer <token>` (any casing) or a bare token. Returns `None` if the header is
/// missing or empty after stripping the scheme.
pub fn parse_bearer(header_value: Option<&str>) -> Option<String> {
    let h = header_value?;
    let t = h
        .strip_prefix("Bearer ")
        .or_else(|| h.strip_prefix("bearer "))
        .unwrap_or(h);
    let t = t.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// A resolved, authenticated worker session handed to request handlers.
///
/// Unlike the axum `AuthenticatedWorker` extractor defined in the `api` module, this is a
/// plain, transport-agnostic struct so the `identity` module stays free of any HTTP
/// dependency.
#[derive(Debug, Clone)]
pub struct AuthenticatedWorker(pub WorkerSession);

/// Verify `bearer` and resolve it to a live [`WorkerSession`].
///
/// Verifies the token (HMAC, expiry, revocation, scope), then looks up the session bound
/// to the credential's worker/swarm. A token that is valid but whose session no longer
/// exists (revoked, disconnected-then-purged) is rejected with
/// [`SwarmError::Unauthenticated`].
pub async fn authenticate_worker(
    service: &IdentityService,
    bearer: &str,
    scope: CredentialScope,
    now: &str,
) -> Result<AuthenticatedWorker> {
    let cred = service.verify_token(bearer, scope, now).await?;
    let session = service
        .store
        .session_by_worker(&cred.swarm_id, &cred.worker_id)
        .await?
        .ok_or_else(|| SwarmError::Unauthenticated(cred.worker_id.clone()))?;
    Ok(AuthenticatedWorker(session))
}
