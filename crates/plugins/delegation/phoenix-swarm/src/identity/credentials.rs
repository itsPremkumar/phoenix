//! Credential issuance, rotation, revocation, and verification.
//!
//! A credential binds one owner + worker + swarm triple and a set of narrow [`CredentialScope`]s.
//! The raw bearer token is returned to the caller exactly once; on the server we persist only
//! `token_hash`, the hex HMAC-SHA256 of the credential id keyed by [`IdentityService::secret`].
//! Verifying a token recomputes that HMAC and compares it in constant time, so we never store
//! (and never need to compare) the raw token itself.

use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use subtle::ConstantTimeEq;
use uuid::Uuid;

/// Compute `hex(HMAC-SHA256(secret, data))`.
fn hmac_hex(secret: &str, data: &str) -> Result<String> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| SwarmError::Invalid(format!("hmac key error: {e}")))?;
    mac.update(data.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Worker identity service: credentials plus the shared session operations defined in
/// [`crate::identity::sessions`].
pub struct IdentityService {
    /// Backing durable store.
    pub store: Arc<dyn SwarmStore>,
    /// Runtime limits and security windows.
    pub config: Arc<SwarmConfig>,
    /// Server-side HMAC key used to verify bearer tokens. Never shared with workers.
    pub secret: String,
}

impl IdentityService {
    /// Build a new identity service. `secret` is the HMAC key; any `Into<String>` works.
    pub fn new(
        store: Arc<dyn SwarmStore>,
        config: Arc<SwarmConfig>,
        secret: impl Into<String>,
    ) -> Self {
        IdentityService {
            store,
            config,
            secret: secret.into(),
        }
    }

    /// Issue a short-lived credential bound to one owner + worker + swarm.
    ///
    /// Returns the persisted [`Credential`] and the raw bearer token
    /// (`"{credential_id}.{hmac_hex}"`). Only `token_hash = hmac_hex` is stored; the raw
    /// token is the caller's responsibility to deliver to the worker exactly once.
    pub async fn issue_credential(
        &self,
        owner_id: &str,
        worker_id: &str,
        swarm_id: &str,
        scopes: Vec<CredentialScope>,
        now: &str,
    ) -> Result<(Credential, String)> {
        let id = Uuid::new_v4().to_string();
        let token_hash = hmac_hex(&self.secret, &id)?;
        let expires_at = super::add_secs_rfc3339(now, self.config.credential_ttl_secs);

        let cred = Credential {
            id: id.clone(),
            owner_id: owner_id.to_string(),
            worker_id: worker_id.to_string(),
            swarm_id: swarm_id.to_string(),
            token_hash: token_hash.clone(),
            scopes,
            issued_at: now.to_string(),
            expires_at,
            rotated_from: None,
            revoked_at: None,
            revoke_reason: None,
        };

        self.store.put_credential(&cred).await?;

        let raw_token = format!("{id}.{token_hash}");
        self.store
            .append_event(&SwarmEvent::new(
                &id,
                Some(swarm_id.to_string()),
                None,
                Some(worker_id.to_string()),
                SwarmEventKind::CredentialIssued,
                serde_json::json!({
                    "owner_id": owner_id,
                    "scopes": cred.scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
                }),
                now,
            ))
            .await?;

        Ok((cred, raw_token))
    }

    /// Rotate a credential: issue a fresh one with the same bindings and scopes, then revoke
    /// the old one (reason `"rotated"`). The new credential records `rotated_from`.
    pub async fn rotate_credential(
        &self,
        credential_id: &str,
        now: &str,
    ) -> Result<(Credential, String)> {
        let old = self
            .store
            .get_credential(credential_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(credential_id.to_string()))?;

        // Revoke the predecessor first.
        self.store
            .revoke_credential(credential_id, now, "rotated")
            .await?;

        // Issue a successor with identical bindings/scopes.
        let (mut new_cred, raw_token) = self
            .issue_credential(
                &old.owner_id,
                &old.worker_id,
                &old.swarm_id,
                old.scopes.clone(),
                now,
            )
            .await?;
        new_cred.rotated_from = Some(old.id.clone());
        self.store.put_credential(&new_cred).await?;

        self.store
            .append_event(&SwarmEvent::new(
                &new_cred.id,
                Some(new_cred.swarm_id.clone()),
                None,
                Some(new_cred.worker_id.clone()),
                SwarmEventKind::CredentialRotated,
                serde_json::json!({ "rotated_from": old.id }),
                now,
            ))
            .await?;

        Ok((new_cred, raw_token))
    }

    /// Revoke a credential by id, recording the human `reason`.
    pub async fn revoke_credential(
        &self,
        credential_id: &str,
        now: &str,
        reason: &str,
    ) -> Result<()> {
        let cred = self
            .store
            .get_credential(credential_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(credential_id.to_string()))?;

        self.store
            .revoke_credential(credential_id, now, reason)
            .await?;

        self.store
            .append_event(&SwarmEvent::new(
                credential_id,
                Some(cred.swarm_id.clone()),
                None,
                Some(cred.worker_id.clone()),
                SwarmEventKind::CredentialRevoked,
                serde_json::json!({ "reason": reason }),
                now,
            ))
            .await?;

        Ok(())
    }

    /// Verify a raw bearer token.
    ///
    /// The token must decode to a known credential id, present an HMAC matching the stored
    /// `token_hash`, be usable at `now` (not revoked, not expired), and carry `scope`.
    /// Otherwise returns [`SwarmError::CredentialInvalid`] (unknown/forged/expired/revoked)
    /// or [`SwarmError::Unauthenticated`] (malformed or missing scope).
    pub async fn verify_token(
        &self,
        raw_token: &str,
        scope: CredentialScope,
        now: &str,
    ) -> Result<Credential> {
        let (cred_id, presented) = raw_token
            .split_once('.')
            .ok_or_else(|| SwarmError::Unauthenticated("malformed bearer token".to_string()))?;

        let cred = self
            .store
            .get_credential(cred_id)
            .await?
            .ok_or_else(|| SwarmError::CredentialInvalid(cred_id.to_string()))?;

        // Constant-time comparison against the stored HMAC.
        let expected = hmac_hex(&self.secret, cred_id)?;
        let matches = bool::from(expected.as_bytes().ct_eq(presented.as_bytes()));
        if !matches {
            return Err(SwarmError::CredentialInvalid(cred_id.to_string()));
        }

        if !cred.is_usable(now) {
            return Err(SwarmError::CredentialInvalid(cred_id.to_string()));
        }

        if !cred.allows(scope) {
            return Err(SwarmError::Unauthenticated(format!(
                "credential {cred_id} lacks scope {}",
                scope.as_str()
            )));
        }

        Ok(cred)
    }
}
