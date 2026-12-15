use crate::peers::{PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

/// Revokes a partially established pairing after a later pairing step failed.
///
/// The revoke is compensating cleanup, so its own failure must never replace
/// the error that caused it. It is not silent either: when it fails, both
/// errors are reported because a pairing that could not be revoked leaves
/// inconsistent peer state behind.
async fn revoke_failed_pairing<R: PeerRepository + ?Sized>(
    repository: &R,
    peer_id: &str,
    cause: PhoenixError,
) -> PhoenixError {
    match repository.revoke_peer_pairing(peer_id).await {
        Ok(_) => cause,
        Err(revoke_error) => PhoenixError::Internal(format!(
            "outbound pairing failed: {cause}; revoking the partial pairing also failed: {revoke_error}"
        )),
    }
}

#[async_trait]
pub trait PeerRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn PeerRepository>;
    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow>;
    async fn peer_identity(&self, fingerprint: &str) -> Result<Option<PeerIdentityRow>>;
    async fn ensure_local_peer_identity(
        &self,
        _name: &str,
        _addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        Err(PhoenixError::Unavailable(
            "local peer identity is not supported by this repository".into(),
        ))
    }
    async fn list_peer_identities(&self, limit: usize) -> Result<Vec<PeerIdentityRow>>;
    async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> Result<PeerInviteRow>;
    async fn latest_open_peer_invite(&self) -> Result<Option<PeerInviteRow>> {
        Err(PhoenixError::Unavailable(
            "active peer invite lookup is not supported by this repository".into(),
        ))
    }
    async fn peer_invite_by_code(&self, code: &str) -> Result<Option<PeerInviteRow>> {
        Ok(self
            .latest_open_peer_invite()
            .await?
            .filter(|invite| invite.code == code))
    }
    async fn rotate_peer_invite(
        &self,
        _suggested_name: &str,
        _created_by: Option<&str>,
        _ttl_secs: i64,
    ) -> Result<PeerInviteRow> {
        Err(PhoenixError::Unavailable(
            "peer code rotation is not supported by this repository".into(),
        ))
    }
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)>;
    async fn accept_peer_invite_with_identity(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        inbound_token: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        let (invite, pairing) = self.accept_peer_invite(code, peer_id, peer_name).await?;
        self.upsert_peer_identity(peer_id, peer_name, addresses)
            .await?;
        self.bind_peer_inbound_token(peer_id, inbound_token).await?;
        Ok((invite, pairing))
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow>;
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
        self.upsert_peer_identity(peer_id, peer_name, addresses)
            .await?;
        self.pair_with_peer(peer_id, scope, hide_from_ui).await?;
        if let Err(error) = self.bind_peer_inbound_token(peer_id, bearer).await {
            return Err(revoke_failed_pairing(self, peer_id, error).await);
        }
        if let Err(error) = self
            .bind_peer_conversation_owner(peer_id, conversation_owner)
            .await
        {
            return Err(revoke_failed_pairing(self, peer_id, error).await);
        }
        self.peer_pairing(peer_id).await?.ok_or_else(|| {
            PhoenixError::Internal("the accepted peer pairing was not readable".into())
        })
    }
    async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>>;
    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>>;
    async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool>;
    async fn bind_peer_inbound_token(&self, _peer_id: &str, _token: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(
            "peer bearer credentials are not supported by this repository".into(),
        ))
    }
    async fn peer_for_inbound_token(&self, _token: &str) -> Result<Option<String>> {
        Err(PhoenixError::Unavailable(
            "peer bearer credentials are not supported by this repository".into(),
        ))
    }
    async fn peer_outbound_token(&self, _peer_id: &str) -> Result<Option<String>> {
        Err(PhoenixError::Unavailable(
            "peer outbound credentials are not supported by this repository".into(),
        ))
    }
    async fn peer_conversation_owner(&self, _peer_id: &str) -> Result<Option<String>> {
        Ok(None)
    }
    async fn bind_peer_conversation_owner(&self, _peer_id: &str, _owner_id: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(
            "peer conversation ownership is not supported by this repository".into(),
        ))
    }
    async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> Result<PeerReceiptRow>;
    async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> Result<Option<PeerReceiptRow>>;
}
