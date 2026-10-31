//! Owner-scoped SurrealDB persistence for peer identities, invites, pairings and receipts.

use crate::{engine::value, SurrealCoreStore};
use crate::{
    peers::{scope_valid, SCOPE_TRANSCRIPT, TRANSPORT_STATE},
    PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow, PeerRepository,
};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use async_trait::async_trait;
use base64::Engine as _;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

const ENCRYPTED_PEER_BEARER_PREFIX: &str = "phoenix-peer-bearer:v1:";

/// Encrypt a retrievable outbound bearer before it is written to SurrealDB.
/// The encryption key stays outside the database and the record context is
/// authenticated as AAD so ciphertext cannot be swapped between pairings.
fn encrypt_peer_bearer(owner_id: &str, peer_id: &str, token: &str) -> Result<String> {
    let encoded_key = std::env::var("PHOENIX_CREDENTIAL_KEY").map_err(|_| {
        PhoenixError::Unavailable(
            "PHOENIX_CREDENTIAL_KEY is required to save peer bearer credentials".into(),
        )
    })?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded_key.trim())
        .map_err(|_| {
            PhoenixError::Invalid(
                "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".into(),
            )
        })?;
    let key: [u8; 32] = key.try_into().map_err(|_| {
        PhoenixError::Invalid("PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".into())
    })?;
    encrypt_peer_bearer_with_key(owner_id, peer_id, token, &key)
}

fn encrypt_peer_bearer_with_key(
    owner_id: &str,
    peer_id: &str,
    token: &str,
    key: &[u8; 32],
) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        PhoenixError::Internal("could not initialize peer bearer encryption".into())
    })?;
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    let aad = format!("phoenix-peer-bearer:v1:{owner_id}:{peer_id}");
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce[..12]),
            Payload {
                msg: token.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| PhoenixError::Internal("peer bearer encryption failed".into()))?;
    Ok(format!(
        "{ENCRYPTED_PEER_BEARER_PREFIX}{}:{}",
        base64::engine::general_purpose::STANDARD.encode(&nonce[..12]),
        base64::engine::general_purpose::STANDARD.encode(ciphertext),
    ))
}

/// Decrypt an encrypted SurrealDB bearer. Legacy plaintext rows are handled by
/// the caller and upgraded on read when the operator key is configured.
fn decrypt_peer_bearer(owner_id: &str, peer_id: &str, stored: &str) -> Result<String> {
    let encoded = stored
        .strip_prefix(ENCRYPTED_PEER_BEARER_PREFIX)
        .ok_or_else(|| PhoenixError::Invalid("peer bearer is not an encrypted envelope".into()))?;
    let (nonce, ciphertext) = encoded.split_once(':').ok_or_else(|| {
        PhoenixError::Invalid("encrypted peer bearer envelope is malformed".into())
    })?;
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY").map_err(|_| {
        PhoenixError::Unavailable(
            "PHOENIX_CREDENTIAL_KEY is required to use peer bearer credentials".into(),
        )
    })?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| {
            PhoenixError::Invalid(
                "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".into(),
            )
        })?;
    let key: [u8; 32] = key.try_into().map_err(|_| {
        PhoenixError::Invalid("PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".into())
    })?;
    decrypt_peer_bearer_with_key(owner_id, peer_id, nonce, ciphertext, &key)
}

fn decrypt_peer_bearer_with_key(
    owner_id: &str,
    peer_id: &str,
    nonce: &str,
    ciphertext: &str,
    key: &[u8; 32],
) -> Result<String> {
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(nonce)
        .map_err(|_| PhoenixError::Invalid("encrypted peer bearer nonce is invalid".into()))?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| {
        PhoenixError::Invalid("encrypted peer bearer nonce has an invalid length".into())
    })?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext)
        .map_err(|_| PhoenixError::Invalid("encrypted peer bearer ciphertext is invalid".into()))?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        PhoenixError::Internal("could not initialize peer bearer decryption".into())
    })?;
    let aad = format!("phoenix-peer-bearer:v1:{owner_id}:{peer_id}");
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| PhoenixError::Invalid("peer bearer authentication failed".into()))?;
    String::from_utf8(plaintext)
        .map_err(|_| PhoenixError::Invalid("decrypted peer bearer is not valid UTF-8".into()))
}

#[cfg(test)]
mod peer_bearer_crypto_tests {
    use super::{
        decrypt_peer_bearer_with_key, encrypt_peer_bearer_with_key, ENCRYPTED_PEER_BEARER_PREFIX,
    };

    #[test]
    fn encrypted_peer_bearer_round_trips_with_matching_pairing_context() {
        let key = [0x5a; 32];
        let envelope =
            encrypt_peer_bearer_with_key("owner-a", "peer-a", "bearer-token-123456", &key)
                .expect("encryption should succeed");
        let encoded = envelope
            .strip_prefix(ENCRYPTED_PEER_BEARER_PREFIX)
            .expect("versioned envelope prefix");
        let (nonce, ciphertext) = encoded.split_once(':').expect("nonce and ciphertext");

        assert_eq!(
            decrypt_peer_bearer_with_key("owner-a", "peer-a", nonce, ciphertext, &key)
                .expect("matching context should decrypt"),
            "bearer-token-123456"
        );
    }

    #[test]
    fn encrypted_peer_bearer_rejects_another_owner_or_peer() {
        let key = [0x31; 32];
        let envelope =
            encrypt_peer_bearer_with_key("owner-a", "peer-a", "bearer-token-123456", &key)
                .expect("encryption should succeed");
        let encoded = envelope
            .strip_prefix(ENCRYPTED_PEER_BEARER_PREFIX)
            .expect("versioned envelope prefix");
        let (nonce, ciphertext) = encoded.split_once(':').expect("nonce and ciphertext");

        assert!(
            decrypt_peer_bearer_with_key("owner-b", "peer-a", nonce, ciphertext, &key).is_err()
        );
        assert!(
            decrypt_peer_bearer_with_key("owner-a", "peer-b", nonce, ciphertext, &key).is_err()
        );
        assert!(
            decrypt_peer_bearer_with_key("owner-a", "peer-a", nonce, ciphertext, &[0x32; 32])
                .is_err()
        );
    }
}

#[cfg(test)]
mod peer_bearer_surreal_tests {
    use super::{Pairing, SurrealPeerRepository, ENCRYPTED_PEER_BEARER_PREFIX};
    use crate::{engine::value, SurrealRepositories};
    use crate::{peers::NETWORK_OWNER, PeerRepository};
    use std::sync::Once;

    fn ensure_test_key() {
        static SET_KEY: Once = Once::new();
        SET_KEY.call_once(|| {
            // Test-only key material for this in-memory SurrealDB test.
            std::env::set_var(
                "PHOENIX_CREDENTIAL_KEY",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            );
        });
    }

    #[tokio::test]
    async fn new_bearers_are_encrypted_and_legacy_rows_upgrade_on_read() {
        ensure_test_key();
        let repositories = SurrealRepositories::open_in_memory("peer-bearer-tests")
            .await
            .expect("in-memory SurrealDB should open");
        let peers = SurrealPeerRepository::new(repositories.core.clone(), NETWORK_OWNER);
        peers
            .upsert_peer_identity("peer-a", "Peer A", &[])
            .await
            .expect("peer identity should persist");
        peers
            .pair_with_peer("peer-a", "transcript", false)
            .await
            .expect("peer should pair");
        peers
            .bind_peer_inbound_token("peer-a", "test-bearer-token-123456")
            .await
            .expect("bearer should persist");

        let read_stored = || async {
            repositories
                .core
                .engine()
                .query_with::<Pairing>(
                    "SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer LIMIT 1;",
                    vec![
                        ("owner", value(NETWORK_OWNER.to_owned())),
                        ("peer", value("peer-a".to_owned())),
                    ],
                )
                .await
                .expect("pairing row should be queryable")
                .into_iter()
                .next()
                .expect("pairing row should exist")
        };

        let stored = read_stored().await;
        assert!(stored
            .outbound_token
            .as_deref()
            .is_some_and(|token| token.starts_with(ENCRYPTED_PEER_BEARER_PREFIX)));
        assert_eq!(
            peers.peer_outbound_token("peer-a").await.unwrap(),
            Some("test-bearer-token-123456".into())
        );

        repositories
            .core
            .engine()
            .query_with::<Pairing>(
                "UPDATE phoenix_peer_pairing SET outbound_token=$legacy WHERE owner_id=$owner AND record_id=$peer RETURN AFTER;",
                vec![
                    ("legacy", value("legacy-peer-bearer-123456".to_owned())),
                    ("owner", value(NETWORK_OWNER.to_owned())),
                    ("peer", value("peer-a".to_owned())),
                ],
            )
            .await
            .expect("legacy bearer should be staged");
        assert_eq!(
            peers.peer_outbound_token("peer-a").await.unwrap(),
            Some("legacy-peer-bearer-123456".into())
        );
        assert!(read_stored()
            .await
            .outbound_token
            .as_deref()
            .is_some_and(|token| token.starts_with(ENCRYPTED_PEER_BEARER_PREFIX)));
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Identity {
    id: RecordId,
    record_id: String,
    #[serde(default)]
    agent_id: Option<String>,
    owner_id: String,
    name: String,
    addresses: String,
    transport_state: String,
    created_at: String,
    updated_at: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Invite {
    id: RecordId,
    record_id: String,
    owner_id: String,
    code: String,
    suggested_name: String,
    state: String,
    expires_at: String,
    created_by: Option<String>,
    created_at: String,
    accepted_by: Option<String>,
    accepted_at: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Pairing {
    id: RecordId,
    record_id: String,
    owner_id: String,
    state: String,
    scope: String,
    hide_from_ui: bool,
    paired_at: String,
    revoked_at: Option<String>,
    /// Local authenticated user that owns peer conversations, if the pairing
    /// was created by a signed-in user. Legacy pairings remain installation-local.
    #[serde(default)]
    conversation_owner_id: Option<String>,
    /// SHA-256 digest of the shared inbound peer bearer. Its plaintext is never
    /// stored in the inbound verification field or exposed through `PeerPairingRow`.
    #[serde(default)]
    inbound_token_hash: Option<String>,
    /// The authenticated encrypted envelope for the outbound bearer. The
    /// plaintext is decrypted only for the outbound transport and never mapped
    /// into `PeerPairingRow`.
    #[serde(default)]
    outbound_token: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Receipt {
    id: RecordId,
    record_id: String,
    owner_id: String,
    message_id: String,
    to_peer_id: String,
    state: String,
    detail: Option<String>,
    created_at: String,
    updated_at: Option<String>,
}

#[derive(Clone)]
pub struct SurrealPeerRepository {
    core: SurrealCoreStore,
    owner_id: String,
}
impl SurrealPeerRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }
    fn err(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn key(parts: &[&str]) -> String {
        let mut digest = Sha256::new();
        for part in parts {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        }
        format!("{:x}", digest.finalize())
    }
    fn identity(row: Identity) -> PeerIdentityRow {
        PeerIdentityRow {
            id: row.record_id,
            agent_id: row.agent_id,
            name: row.name,
            addresses: row.addresses,
            transport_state: row.transport_state,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
    fn invite(row: Invite) -> PeerInviteRow {
        PeerInviteRow {
            id: row.record_id,
            code: row.code,
            suggested_name: row.suggested_name,
            state: row.state,
            expires_at: row.expires_at,
            created_by: row.created_by,
            created_at: row.created_at,
            accepted_by: row.accepted_by,
            accepted_at: row.accepted_at,
        }
    }
    fn pairing(row: Pairing) -> PeerPairingRow {
        PeerPairingRow {
            peer_id: row.record_id,
            state: row.state,
            scope: row.scope,
            hide_from_ui: row.hide_from_ui,
            paired_at: row.paired_at,
            revoked_at: row.revoked_at,
        }
    }
    fn receipt(row: Receipt) -> PeerReceiptRow {
        PeerReceiptRow {
            id: row.record_id,
            message_id: row.message_id,
            to_peer_id: row.to_peer_id,
            state: row.state,
            detail: row.detail,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait]
impl PeerRepository for SurrealPeerRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn PeerRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        if fingerprint.trim().is_empty() || name.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "an identity needs a fingerprint and a name".into(),
            ));
        }
        let fingerprint = fingerprint.trim().to_string();
        let key = Self::key(&[&self.owner_id, &fingerprint]);
        let existing: Vec<Identity> = self.core.engine().query_with(
            "SELECT * FROM phoenix_peer_identity WHERE owner_id=$owner AND record_id=$record_id LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("record_id", value(fingerprint.clone()))],
        ).await.map_err(Self::err)?;
        let created_at = existing
            .first()
            .map(|row| row.created_at.clone())
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        let agent_id = existing
            .first()
            .and_then(|row| row.agent_id.clone())
            .or_else(|| {
                (fingerprint == "__phoenix_local_installation__")
                    .then(|| format!("phoenix-{}", uuid::Uuid::new_v4()))
            });
        let record = Identity {
            id: RecordId::new("phoenix_peer_identity", key.as_str()),
            record_id: fingerprint,
            agent_id,
            owner_id: self.owner_id.clone(),
            name: name.trim().into(),
            addresses: serde_json::to_string(addresses).unwrap_or_else(|_| "[]".into()),
            transport_state: TRANSPORT_STATE.into(),
            created_at,
            updated_at: Some(chrono::Utc::now().to_rfc3339()),
        };
        let rows: Vec<Identity> = self.core.engine().query_with("UPSERT type::record('phoenix_peer_identity', $key) SET record_id=$record_id, agent_id=$agent_id, owner_id=$owner, name=$name, addresses=$addresses, transport_state=$transport, created_at=created_at ?? $now, updated_at=$now RETURN AFTER;", vec![("key", value(key)), ("record_id", value(record.record_id)), ("agent_id", crate::engine::optional(record.agent_id)), ("owner", value(record.owner_id)), ("name", value(record.name)), ("addresses", value(record.addresses)), ("transport", value(record.transport_state)), ("now", value(record.created_at))]).await.map_err(Self::err)?;
        rows.into_iter().next().map(Self::identity).ok_or_else(|| {
            PhoenixError::Internal("the identity was written and cannot be read".into())
        })
    }

    async fn peer_identity(&self, fingerprint: &str) -> Result<Option<PeerIdentityRow>> {
        let rows: Vec<Identity> = self.core.engine().query_with("SELECT * FROM phoenix_peer_identity WHERE owner_id=$owner AND record_id=$record_id LIMIT 1;", vec![("owner", value(self.owner_id.clone())), ("record_id", value(fingerprint.trim().to_string()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().next().map(Self::identity))
    }
    async fn ensure_local_peer_identity(
        &self,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        const LOCAL_ID: &str = "__phoenix_local_installation__";
        if name.trim().is_empty() || name.trim().len() > 120 {
            return Err(PhoenixError::Invalid(
                "the local peer name must contain between 1 and 120 bytes".into(),
            ));
        }
        let existing = self.peer_identity(LOCAL_ID).await?;
        let name = existing
            .as_ref()
            .map(|identity| identity.name.as_str())
            .unwrap_or(name.trim())
            .to_owned();
        self.upsert_peer_identity(LOCAL_ID, &name, addresses).await
    }
    async fn list_peer_identities(&self, limit: usize) -> Result<Vec<PeerIdentityRow>> {
        let rows: Vec<Identity> = self.core.engine().query_with("SELECT * FROM phoenix_peer_identity WHERE owner_id=$owner AND record_id != '' ORDER BY created_at DESC LIMIT $limit;", vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.max(1) as i64))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::identity).collect())
    }
    async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> Result<PeerInviteRow> {
        if !(1..=86_400).contains(&ttl_secs) {
            return Err(PhoenixError::Invalid(
                "peer invite TTL must be between 1 and 86400 seconds".into(),
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let code = format!("phx-peer-1:{}", uuid::Uuid::new_v4().simple());
        let now = chrono::Utc::now();
        let row = Invite {
            id: RecordId::new(
                "phoenix_peer_invite",
                Self::key(&[&self.owner_id, &id]).as_str(),
            ),
            record_id: id,
            owner_id: self.owner_id.clone(),
            code,
            suggested_name: suggested_name.trim().into(),
            state: "open".into(),
            expires_at: (now + chrono::Duration::seconds(ttl_secs)).to_rfc3339(),
            created_by: created_by.map(str::to_owned),
            created_at: now.to_rfc3339(),
            accepted_by: None,
            accepted_at: None,
        };
        let _: Option<Invite> = self
            .core
            .engine()
            .db()
            .create(row.id.clone())
            .content(row.clone())
            .await
            .map_err(Self::err)?;
        Ok(Self::invite(row))
    }
    async fn latest_open_peer_invite(&self) -> Result<Option<PeerInviteRow>> {
        let rows: Vec<Invite> = self.core.engine().query_with(
            "SELECT * FROM phoenix_peer_invite WHERE owner_id=$owner AND state='open' ORDER BY created_at DESC LIMIT 1;",
            vec![("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::err)?;
        let Some(invite) = rows.into_iter().next() else {
            return Ok(None);
        };
        let expires =
            chrono::DateTime::parse_from_rfc3339(&invite.expires_at).map_err(|error| {
                PhoenixError::Storage(format!("peer invite expiry is invalid: {error}"))
            })?;
        Ok((expires > chrono::Utc::now()).then(|| Self::invite(invite)))
    }
    async fn peer_invite_by_code(&self, code: &str) -> Result<Option<PeerInviteRow>> {
        let rows: Vec<Invite> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM phoenix_peer_invite WHERE owner_id=$owner AND code=$code LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("code", value(code.trim().to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        let Some(invite) = rows.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(Self::invite(invite)))
    }
    async fn rotate_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> Result<PeerInviteRow> {
        if !(1..=86_400).contains(&ttl_secs) {
            return Err(PhoenixError::Invalid(
                "peer invite TTL must be between 1 and 86400 seconds".into(),
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now();
        let row = Invite {
            id: RecordId::new(
                "phoenix_peer_invite",
                Self::key(&[&self.owner_id, &id]).as_str(),
            ),
            record_id: id,
            owner_id: self.owner_id.clone(),
            code: format!("phx-peer-1:{}", uuid::Uuid::new_v4().simple()),
            suggested_name: suggested_name.trim().to_owned(),
            state: "open".into(),
            expires_at: (now + chrono::Duration::seconds(ttl_secs)).to_rfc3339(),
            created_by: created_by.map(str::to_owned),
            created_at: now.to_rfc3339(),
            accepted_by: None,
            accepted_at: None,
        };
        let owner = self.owner_id.clone();
        let engine = self.core.engine().clone();
        let persisted = engine
            .transaction(move |transaction| {
                let invite = row.clone();
                Box::pin(async move {
                    transaction
                        .query("UPDATE phoenix_peer_invite SET state='expired' WHERE owner_id=$owner AND state='open';")
                        .bind(("owner", value(owner)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let mut response = transaction
                        .query("CREATE $id CONTENT $row RETURN AFTER;")
                        .bind(("id", value(invite.id.clone())))
                        .bind(("row", value(invite)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let mut rows: Vec<Invite> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    rows.pop().ok_or_else(|| {
                        crate::SurrealError::Record(
                            "rotated peer code was created but could not be read".into(),
                        )
                    })
                })
            })
            .await
            .map_err(Self::err)?;
        Ok(Self::invite(persisted))
    }
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        self.accept_peer_invite_with_identity(code, peer_id, peer_name, &[], "")
            .await
    }
    async fn accept_peer_invite_with_identity(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        inbound_token: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        let code = code.trim().to_string();
        let peer_id = peer_id.trim();
        if peer_id.is_empty() {
            return Err(PhoenixError::Invalid("a pairing needs the peer".into()));
        }
        let owner = self.owner_id.clone();
        let peer_id = peer_id.to_string();
        let peer_name = peer_name.trim().to_string();
        let identity_addresses = (!addresses.is_empty())
            .then(|| serde_json::to_string(addresses).unwrap_or_else(|_| "[]".into()));
        let inbound_token_hash = (!inbound_token.is_empty())
            .then(|| format!("{:x}", Sha256::digest(inbound_token.trim().as_bytes())));
        let outbound_token = if inbound_token.trim().is_empty() {
            None
        } else {
            Some(encrypt_peer_bearer(
                &self.owner_id,
                &peer_id,
                inbound_token.trim(),
            )?)
        };
        let invite_code = code.clone();
        let engine = self.core.engine().clone();
        let outcome = engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM phoenix_peer_invite WHERE owner_id=$owner AND code=$code AND state='open' LIMIT 1;")
                        .bind(("owner", value(owner.clone())))
                        .bind(("code", value(invite_code.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let mut open: Vec<Invite> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let Some(candidate) = open.pop() else {
                        let mut response = transaction
                            .query("SELECT * FROM phoenix_peer_invite WHERE owner_id=$owner AND code=$code LIMIT 1;")
                            .bind(("owner", value(owner.clone())))
                            .bind(("code", value(invite_code.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let existing: Vec<Invite> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        return Ok(Err(if existing.is_empty() {
                            "invite_missing".to_string()
                        } else {
                            "the invite was already taken".to_string()
                        }));
                    };

                    let now = chrono::Utc::now();
                    let expiry = chrono::DateTime::parse_from_rfc3339(&candidate.expires_at)
                        .map_err(|error| crate::SurrealError::Record(format!("the invite expiry is invalid: {error}")))?;
                    if expiry <= now {
                        transaction
                            .query("UPDATE $id SET state='expired' WHERE state='open';")
                            .bind(("id", value(candidate.id.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        return Ok(Err("the invite has expired".to_string()));
                    }

                    let mut response = transaction
                        .query("SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer LIMIT 1;")
                        .bind(("owner", value(owner.clone())))
                        .bind(("peer", value(peer_id.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let pairings: Vec<Pairing> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if pairings.iter().any(|pairing| pairing.state == "revoked") {
                        return Ok(Err("a revoked peer must be deleted before it can be paired again".to_string()));
                    }

                    let accepted_at = now.to_rfc3339();
                    let mut response = transaction
                        .query("UPDATE $id SET state='accepted', accepted_by=$peer, accepted_at=$now WHERE state='open' RETURN AFTER;")
                        .bind(("id", value(candidate.id.clone())))
                        .bind(("peer", value(peer_id.clone())))
                        .bind(("now", value(accepted_at.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let accepted: Vec<Invite> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let Some(invite) = accepted.into_iter().next() else {
                        return Ok(Err("the invite was already taken".to_string()));
                    };

                    let mut response = transaction
                        .query("SELECT * FROM phoenix_peer_identity WHERE owner_id=$owner AND record_id=$peer LIMIT 1;")
                        .bind(("owner", value(owner.clone())))
                        .bind(("peer", value(peer_id.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let identities: Vec<Identity> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if identities.is_empty() {
                        let identity_key = Self::key(&[&owner, &peer_id]);
                        let identity = Identity {
                            id: RecordId::new("phoenix_peer_identity", identity_key.as_str()),
                            record_id: peer_id.clone(),
                            agent_id: None,
                            owner_id: owner.clone(),
                            name: peer_name.clone(),
                            addresses: identity_addresses.clone().unwrap_or_else(|| "[]".into()),
                            transport_state: TRANSPORT_STATE.into(),
                            created_at: accepted_at.clone(),
                            updated_at: Some(accepted_at.clone()),
                        };
                        transaction
                            .query("UPSERT $id CONTENT $row;")
                            .bind(("id", value(identity.id.clone())))
                            .bind(("row", value(identity)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    } else if let Some(addresses) = identity_addresses.as_ref() {
                        transaction
                            .query("UPDATE $id SET name=$name, addresses=$addresses, updated_at=$now;")
                            .bind(("id", value(identities[0].id.clone())))
                            .bind(("name", value(peer_name.clone())))
                            .bind(("addresses", value(addresses.clone())))
                            .bind(("now", value(accepted_at.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    }

                    let pairing_key = Self::key(&[&owner, &peer_id]);
                    let pairing_id = RecordId::new("phoenix_peer_pairing", pairing_key.as_str());
                    let pairing = Pairing {
                        id: pairing_id.clone(),
                        record_id: peer_id,
                        owner_id: owner,
                        state: "paired".into(),
                        scope: SCOPE_TRANSCRIPT.into(),
                        hide_from_ui: false,
                        paired_at: pairings
                            .first()
                            .map(|pairing| pairing.paired_at.clone())
                            .unwrap_or(accepted_at),
                        revoked_at: None,
                        conversation_owner_id: candidate.created_by.clone(),
                        inbound_token_hash: inbound_token_hash.clone(),
                        outbound_token: outbound_token.clone(),
                    };
                    transaction
                        .query("UPSERT $id CONTENT $row;")
                        .bind(("id", value(pairing_id)))
                        .bind(("row", value(pairing.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    Ok(Ok((invite, pairing)))
                })
            })
            .await
            .map_err(Self::err)?;
        match outcome {
            Ok((invite, pairing)) => Ok((Self::invite(invite), Self::pairing(pairing))),
            Err(issue) if issue == "invite_missing" => Err(PhoenixError::NotFound {
                entity: "invite",
                id: code,
            }),
            Err(issue) => Err(PhoenixError::Invalid(issue)),
        }
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow> {
        let peer_id = peer_id.trim();
        if !scope_valid(scope) {
            return Err(PhoenixError::Invalid(
                "a pairing's scope must be one of `reports`, `transcript`, `full`".into(),
            ));
        }
        if peer_id.is_empty() {
            return Err(PhoenixError::Invalid("a pairing needs the peer".into()));
        }
        if self.peer_identity(peer_id).await?.is_none() {
            return Err(PhoenixError::Invalid(format!(
                "the peer `{peer_id}` is not known; the peer must be introduced before it is paired"
            )));
        }
        if self
            .peer_pairing(peer_id)
            .await?
            .is_some_and(|p| p.state == "revoked")
        {
            return Err(PhoenixError::Invalid(
                "a revoked peer must be deleted before it can be paired again".into(),
            ));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let key = Self::key(&[&self.owner_id, peer_id]);
        let rows: Vec<Pairing> = self.core.engine().query_with("UPSERT type::record('phoenix_peer_pairing',$key) SET record_id=$peer, owner_id=$owner, state='paired', scope=$scope, hide_from_ui=$hide, paired_at=paired_at ?? $now, revoked_at=NONE RETURN AFTER;", vec![("key", value(key)), ("peer", value(peer_id.to_string())), ("owner", value(self.owner_id.clone())), ("scope", value(scope.to_string())), ("hide", value(hide_from_ui)), ("now", value(now))]).await.map_err(Self::err)?;
        rows.into_iter().next().map(Self::pairing).ok_or_else(|| {
            PhoenixError::Internal("the pairing was written and cannot be read".into())
        })
    }
    async fn establish_outbound_pairing(
        &self,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        scope: &str,
        hide_from_ui: bool,
        bearer: &str,
        conversation_owner: &str,
    ) -> Result<PeerPairingRow> {
        let peer_id = peer_id.trim();
        let peer_name = peer_name.trim();
        let conversation_owner = conversation_owner.trim();
        let bearer = bearer.trim();
        if peer_id.is_empty()
            || peer_id.len() > 256
            || peer_name.is_empty()
            || peer_name.len() > 120
        {
            return Err(PhoenixError::Invalid(
                "an outbound pairing needs a bounded peer id and name".into(),
            ));
        }
        if !scope_valid(scope) {
            return Err(PhoenixError::Invalid(
                "a pairing's scope must be one of `reports`, `transcript`, `full`".into(),
            ));
        }
        if !(16..=256).contains(&bearer.len()) {
            return Err(PhoenixError::Invalid(
                "peer bearer must be 16 to 256 bytes".into(),
            ));
        }
        if conversation_owner.is_empty() || conversation_owner.len() > 256 {
            return Err(PhoenixError::Invalid(
                "peer conversation ownership needs a bounded owner id".into(),
            ));
        }
        if addresses.len() > 8 || addresses.iter().any(|address| address.len() > 2048) {
            return Err(PhoenixError::Invalid(
                "peer pairing addresses exceed the supported limits".into(),
            ));
        }

        let owner = self.owner_id.clone();
        let peer_id = peer_id.to_owned();
        let peer_name = peer_name.to_owned();
        let conversation_owner = conversation_owner.to_owned();
        let scope = scope.to_owned();
        let addresses = serde_json::to_string(addresses).map_err(|error| {
            PhoenixError::Internal(format!("could not encode peer addresses: {error}"))
        })?;
        let digest = format!("{:x}", Sha256::digest(bearer.as_bytes()));
        let encrypted_bearer = encrypt_peer_bearer(&owner, &peer_id, bearer)?;
        let identity_key = Self::key(&[&owner, &peer_id]);
        let pairing_key = identity_key.clone();
        let now = chrono::Utc::now().to_rfc3339();
        let engine = self.core.engine().clone();
        let pairing = engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer LIMIT 1;")
                        .bind(("owner", value(owner.clone())))
                        .bind(("peer", value(peer_id.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let existing: Vec<Pairing> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if existing.iter().any(|row| row.state == "revoked") {
                        return Ok(Err(
                            "a revoked peer must be deleted before it can be paired again".to_owned(),
                        ));
                    }

                    transaction
                        .query("UPSERT type::record('phoenix_peer_identity',$key) SET record_id=$peer, agent_id=agent_id ?? NONE, owner_id=$owner, name=$name, addresses=$addresses, transport_state=$transport, created_at=created_at ?? $now, updated_at=$now;")
                        .bind(("key", value(identity_key)))
                        .bind(("peer", value(peer_id.clone())))
                        .bind(("owner", value(owner.clone())))
                        .bind(("name", value(peer_name)))
                        .bind(("addresses", value(addresses)))
                        .bind(("transport", value(TRANSPORT_STATE.to_owned())))
                        .bind(("now", value(now.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;

                    let mut response = transaction
                        .query("UPSERT type::record('phoenix_peer_pairing',$key) SET record_id=$peer, owner_id=$owner, state='paired', scope=$scope, hide_from_ui=$hide, paired_at=paired_at ?? $now, revoked_at=NONE, conversation_owner_id=$conversation_owner, inbound_token_hash=$digest, outbound_token=$bearer RETURN AFTER;")
                        .bind(("key", value(pairing_key)))
                        .bind(("peer", value(peer_id)))
                        .bind(("owner", value(owner)))
                        .bind(("scope", value(scope)))
                        .bind(("hide", value(hide_from_ui)))
                        .bind(("now", value(now)))
                        .bind(("conversation_owner", value(conversation_owner)))
                        .bind(("digest", value(digest)))
                        .bind(("bearer", value(encrypted_bearer)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let rows: Vec<Pairing> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let pairing = rows.into_iter().next().ok_or_else(|| {
                        crate::SurrealError::Record(format!(
                            "the outbound pairing transaction returned no pairing record"
                        ))
                    })?;
                    Ok(Ok(pairing))
                })
            })
            .await
            .map_err(Self::err)?;
        match pairing {
            Ok(pairing) => Ok(Self::pairing(pairing)),
            Err(message) => Err(PhoenixError::Invalid(message)),
        }
    }
    async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>> {
        let rows: Vec<Pairing> = self.core.engine().query_with("SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer LIMIT 1;", vec![("owner", value(self.owner_id.clone())), ("peer", value(peer_id.trim().to_string()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().next().map(Self::pairing))
    }
    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>> {
        let rows: Vec<Pairing> = self.core.engine().query_with("SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND state='paired' ORDER BY paired_at ASC;", vec![("owner", value(self.owner_id.clone()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::pairing).collect())
    }
    async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool> {
        let rows: Vec<Pairing> = self.core.engine().query_with("UPDATE phoenix_peer_pairing SET state='revoked', revoked_at=$now, inbound_token_hash=NONE, outbound_token=NONE WHERE owner_id=$owner AND record_id=$peer AND state='paired' RETURN AFTER;", vec![("now", value(chrono::Utc::now().to_rfc3339())), ("owner", value(self.owner_id.clone())), ("peer", value(peer_id.trim().to_string()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn bind_peer_inbound_token(&self, peer_id: &str, token: &str) -> Result<()> {
        let peer_id = peer_id.trim();
        let token = token.trim();
        if peer_id.is_empty() || token.len() < 16 || token.len() > 256 {
            return Err(PhoenixError::Invalid(
                "peer bearer must be 16 to 256 bytes and have a peer id".into(),
            ));
        }
        let encrypted_bearer = encrypt_peer_bearer(&self.owner_id, peer_id, token)?;
        let digest = format!("{:x}", Sha256::digest(token.as_bytes()));
        // One write binds both halves of the shared bearer: the digest that authenticates
        // this peer's inbound traffic, and the bearer itself, which this installation must
        // present when it delivers outbound. Splitting them would allow a peer that can be
        // authenticated but never called.
        let rows: Vec<Pairing> = self.core.engine().query_with(
            "UPDATE phoenix_peer_pairing SET inbound_token_hash=$digest, outbound_token=$bearer WHERE owner_id=$owner AND record_id=$peer AND state='paired' RETURN AFTER;",
            vec![
                ("digest", value(digest)),
                ("bearer", value(encrypted_bearer)),
                ("owner", value(self.owner_id.clone())),
                ("peer", value(peer_id.to_string())),
            ],
        ).await.map_err(Self::err)?;
        if rows.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "active peer pairing",
                id: peer_id.to_string(),
            });
        }
        Ok(())
    }
    async fn peer_for_inbound_token(&self, token: &str) -> Result<Option<String>> {
        let token = token.trim();
        if token.len() < 16 || token.len() > 256 {
            return Ok(None);
        }
        let digest = format!("{:x}", Sha256::digest(token.as_bytes()));
        let rows: Vec<Pairing> = self.core.engine().query_with(
            "SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND inbound_token_hash=$digest AND state='paired' LIMIT 2;",
            vec![("owner", value(self.owner_id.clone())), ("digest", value(digest))],
        ).await.map_err(Self::err)?;
        if rows.len() > 1 {
            return Err(PhoenixError::Storage(
                "peer bearer digest is ambiguous within this installation".into(),
            ));
        }
        Ok(rows.into_iter().next().map(|row| row.record_id))
    }
    async fn peer_outbound_token(&self, peer_id: &str) -> Result<Option<String>> {
        let peer_id = peer_id.trim();
        let rows: Vec<Pairing> = self.core.engine().query_with(
            "SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer AND state='paired' LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("peer", value(peer_id.to_string()))],
        ).await.map_err(Self::err)?;
        // A revoked pairing resolves to nothing: the credential dies with the pairing.
        let Some(stored) = rows.into_iter().next().and_then(|row| row.outbound_token) else {
            return Ok(None);
        };
        if stored.starts_with(ENCRYPTED_PEER_BEARER_PREFIX) {
            return decrypt_peer_bearer(&self.owner_id, peer_id, &stored).map(Some);
        }

        // Preserve existing installations that have not configured the external
        // encryption key. Once the key is configured, upgrade legacy plaintext
        // in place before returning the bearer. Conditional update prevents a
        // concurrent rotation from causing the old value to be resurrected.
        if std::env::var_os("PHOENIX_CREDENTIAL_KEY").is_some() {
            let encrypted = encrypt_peer_bearer(&self.owner_id, peer_id, &stored)?;
            let upgraded: Vec<Pairing> = self.core.engine().query_with(
                "UPDATE phoenix_peer_pairing SET outbound_token=$encrypted WHERE owner_id=$owner AND record_id=$peer AND state='paired' AND outbound_token=$legacy RETURN AFTER;",
                vec![
                    ("encrypted", value(encrypted)),
                    ("owner", value(self.owner_id.clone())),
                    ("peer", value(peer_id.to_string())),
                    ("legacy", value(stored.clone())),
                ],
            ).await.map_err(Self::err)?;
            if upgraded.is_empty() {
                return Ok(None);
            }
        }
        Ok(Some(stored))
    }
    async fn peer_conversation_owner(&self, peer_id: &str) -> Result<Option<String>> {
        let rows: Vec<Pairing> = self.core.engine().query_with(
            "SELECT * FROM phoenix_peer_pairing WHERE owner_id=$owner AND record_id=$peer AND state='paired' LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("peer", value(peer_id.trim().to_string()))],
        ).await.map_err(Self::err)?;
        Ok(rows
            .into_iter()
            .next()
            .and_then(|row| row.conversation_owner_id))
    }
    async fn bind_peer_conversation_owner(&self, peer_id: &str, owner_id: &str) -> Result<()> {
        let peer_id = peer_id.trim();
        let owner_id = owner_id.trim();
        if peer_id.is_empty() || owner_id.is_empty() || owner_id.len() > 256 {
            return Err(PhoenixError::Invalid(
                "peer conversation ownership needs a bounded peer and owner id".into(),
            ));
        }
        let rows: Vec<Pairing> = self.core.engine().query_with(
            "UPDATE phoenix_peer_pairing SET conversation_owner_id=$conversation_owner WHERE owner_id=$owner AND record_id=$peer AND state='paired' RETURN AFTER;",
            vec![
                ("conversation_owner", value(owner_id.to_string())),
                ("owner", value(self.owner_id.clone())),
                ("peer", value(peer_id.to_string())),
            ],
        ).await.map_err(Self::err)?;
        if rows.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "active peer pairing",
                id: peer_id.to_string(),
            });
        }
        Ok(())
    }
    async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> Result<PeerReceiptRow> {
        if !matches!(state, "sent" | "delivered" | "read" | "failed") {
            return Err(PhoenixError::Invalid(format!(
                "a receipt is one of sent, delivered, read, failed, not `{state}`"
            )));
        }
        let message_id = message_id.trim();
        let to_peer_id = to_peer_id.trim();
        let record_id = self
            .peer_receipt(message_id, to_peer_id)
            .await?
            .map(|receipt| receipt.id)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let now = chrono::Utc::now().to_rfc3339();
        let key = Self::key(&[&self.owner_id, message_id, to_peer_id]);
        let rows: Vec<Receipt> = self.core.engine().query_with("UPSERT type::record('phoenix_peer_receipt',$key) SET record_id=$record_id, owner_id=$owner, message_id=$message, to_peer_id=$peer, state=$state, detail=$detail, created_at=created_at ?? $now, updated_at=$now RETURN AFTER;", vec![("key",value(key)),("record_id",value(record_id)),("owner",value(self.owner_id.clone())),("message",value(message_id.to_string())),("peer",value(to_peer_id.to_string())),("state",value(state.to_string())),("detail",crate::engine::optional(detail.map(str::to_string))),("now",value(now))]).await.map_err(Self::err)?;
        rows.into_iter().next().map(Self::receipt).ok_or_else(|| {
            PhoenixError::Internal("the receipt was written and cannot be read".into())
        })
    }
    async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> Result<Option<PeerReceiptRow>> {
        let rows: Vec<Receipt> = self.core.engine().query_with("SELECT * FROM phoenix_peer_receipt WHERE owner_id=$owner AND message_id=$message AND to_peer_id=$peer LIMIT 1;", vec![("owner",value(self.owner_id.clone())),("message",value(message_id.trim().to_string())),("peer",value(to_peer_id.trim().to_string()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().next().map(Self::receipt))
    }
}
