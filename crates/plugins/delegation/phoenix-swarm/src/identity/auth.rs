use crate::error::{Result, SwarmError};
use crate::types::*;

use super::credentials::IdentityService;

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

#[derive(Debug, Clone)]
pub struct AuthenticatedWorker(pub WorkerSession);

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
