use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use subtle::ConstantTimeEq;
use uuid::Uuid;

fn hmac_hex(secret: &str, data: &str) -> Result<String> {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| SwarmError::Invalid(format!("hmac key error: {e}")))?;
    mac.update(data.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

pub struct IdentityService {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
    pub secret: String,
}

impl IdentityService {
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

        self.store
            .revoke_credential(credential_id, now, "rotated")
            .await?;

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
