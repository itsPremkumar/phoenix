//! Owner-scoped persistence contract for the peer network.

use crate::peers::{PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow};
use async_trait::async_trait;
use phoenix_core::Result;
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
    async fn list_peer_identities(&self, limit: usize) -> Result<Vec<PeerIdentityRow>>;
    async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> Result<PeerInviteRow>;
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)>;
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow>;
    async fn peer_pairing(&self, peer_id: &str) -> Result<Option<PeerPairingRow>>;
    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>>;
    async fn revoke_peer_pairing(&self, peer_id: &str) -> Result<bool>;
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
