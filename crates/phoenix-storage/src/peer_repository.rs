//! Owner-scoped persistence contract for the peer network.

use crate::peers::{PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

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
    /// Ensure that the local installation identity exists exactly once and
    /// refresh its advertised addresses without overwriting a configured name.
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
    /// Return the most recent unexpired, unused local invitation for an
    /// explicitly authorized status projection.
    async fn latest_open_peer_invite(&self) -> Result<Option<PeerInviteRow>> {
        Err(PhoenixError::Unavailable(
            "active peer invite lookup is not supported by this repository".into(),
        ))
    }
    /// Look up an invite by its secret code. Adapters may override this to
    /// search historical as well as current invites for replay reporting.
    async fn peer_invite_by_code(&self, code: &str) -> Result<Option<PeerInviteRow>> {
        Ok(self.latest_open_peer_invite().await?.filter(|invite| invite.code == code))
    }
    /// Replace all open local peer codes and mint a new single-use code. The
    /// plaintext is returned once for the operator to share; ingress stores a
    /// digest on acceptance.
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
    /// Consume an invite and persist the remote identity plus its inbound
    /// bearer. SurrealDB implements this as one transaction; compatibility
    /// repositories use the same operations sequentially.
    async fn accept_peer_invite_with_identity(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        inbound_token: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        let (invite, pairing) = self.accept_peer_invite(code, peer_id, peer_name).await?;
        self.upsert_peer_identity(peer_id, peer_name, addresses).await?;
        self.bind_peer_inbound_token(peer_id, inbound_token).await?;
        Ok((invite, pairing))
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow>;
    /// Persist the local half of an accepted outbound pairing. Implementations
    /// should commit identity, pairing, bearer and conversation ownership as one
    /// unit when their database supports transactions. Compatibility stores use
    /// compensating revocation if a later write fails.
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
        self.upsert_peer_identity(peer_id, peer_name, addresses).await?;
        self.pair_with_peer(peer_id, scope, hide_from_ui).await?;
        if let Err(error) = self.bind_peer_inbound_token(peer_id, bearer).await {
            let _ = self.revoke_peer_pairing(peer_id).await;
            return Err(error);
        }
        if let Err(error) = self
            .bind_peer_conversation_owner(peer_id, conversation_owner)
            .await
        {
            let _ = self.revoke_peer_pairing(peer_id).await;
            return Err(error);
        }
        self.peer_pairing(peer_id)
            .await?
            .ok_or_else(|| PhoenixError::Internal("the accepted peer pairing was not readable".into()))
    }
    async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>>;
    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>>;
    async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool>;
    /// Bind the shared bearer for a peer. Implementations must require an active pairing,
    /// must persist only a one-way digest for inbound verification, and must keep the
    /// bearer retrievable through [`PeerRepository::peer_outbound_token`] so outbound
    /// delivery can authenticate. The SurrealDB primary repository must protect the
    /// retrievable bearer at rest; the bearer must never be returned by a pairing row.
    async fn bind_peer_inbound_token(&self, _peer_id: &str, _token: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(
            "peer bearer credentials are not supported by this repository".into(),
        ))
    }
    /// Resolve an active peer from its inbound bearer. This is an authentication
    /// lookup and must return no result for unpaired or revoked peers.
    async fn peer_for_inbound_token(&self, _token: &str) -> Result<Option<String>> {
        Err(PhoenixError::Unavailable(
            "peer bearer credentials are not supported by this repository".into(),
        ))
    }
    /// Return the shared bearer this installation presents when delivering to the peer.
    ///
    /// Only the outbound transport may call this, and the value must never be copied into
    /// a row, log line or response body. Repositories without credential support fail
    /// closed rather than delivering unauthenticated.
    async fn peer_outbound_token(&self, _peer_id: &str) -> Result<Option<String>> {
        Err(PhoenixError::Unavailable(
            "peer outbound credentials are not supported by this repository".into(),
        ))
    }
    /// Resolve the local conversation owner assigned when this peer was paired.
    /// Installation-scoped repositories must not infer a user owner from the
    /// untrusted inbound envelope.
    async fn peer_conversation_owner(&self, _peer_id: &str) -> Result<Option<String>> {
        Ok(None)
    }
    /// Bind an already paired peer to the authenticated account that initiated
    /// the pairing. Implementations must not change the peer identity's global
    /// installation scope.
    async fn bind_peer_conversation_owner(
        &self,
        _peer_id: &str,
        _owner_id: &str,
    ) -> Result<()> {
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

#[async_trait]
impl PeerRepository for crate::Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn PeerRepository> {
        Arc::new(self.clone())
    }
    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        crate::Store::upsert_peer_identity(self, fingerprint, name, addresses).await
    }
    async fn peer_identity(&self, fingerprint: &str) -> Result<Option<PeerIdentityRow>> {
        crate::Store::peer_identity(self, fingerprint).await
    }
    async fn ensure_local_peer_identity(
        &self,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        crate::Store::ensure_local_peer_identity(self, name, addresses).await
    }
    async fn list_peer_identities(&self, limit: usize) -> Result<Vec<PeerIdentityRow>> {
        crate::Store::list_peer_identities(self, limit).await
    }
    async fn create_peer_invite(
        &self,
        name: &str,
        by: Option<&str>,
        ttl: i64,
    ) -> Result<PeerInviteRow> {
        crate::Store::create_peer_invite(self, name, by, ttl).await
    }
    async fn latest_open_peer_invite(&self) -> Result<Option<PeerInviteRow>> {
        crate::Store::latest_open_peer_invite(self).await
    }
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        crate::Store::accept_peer_invite(self, code, peer_id, name).await
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide: bool,
    ) -> Result<PeerPairingRow> {
        crate::Store::pair_with_peer(self, peer_id, scope, hide).await
    }
    async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>> {
        crate::Store::peer_pairing(self, peer_id).await
    }
    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>> {
        crate::Store::list_peer_pairings(self).await
    }
    async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool> {
        crate::Store::revoke_peer_pairing(self, peer_id).await
    }
    async fn record_peer_receipt(
        &self,
        message_id: &str,
        peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> Result<PeerReceiptRow> {
        crate::Store::record_peer_receipt(self, message_id, peer_id, state, detail).await
    }
    async fn peer_receipt(
        &self,
        message_id: &str,
        peer_id: &str,
    ) -> Result<Option<PeerReceiptRow>> {
        crate::Store::peer_receipt(self, message_id, peer_id).await
    }
}
