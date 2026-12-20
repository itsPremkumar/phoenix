//! Pins the contract default `PeerRepository::establish_outbound_pairing`.
//!
//! When a step after the pairing write fails, the default revokes the partial
//! pairing. That revoke is compensating cleanup: it must never replace the
//! error that caused it, but it must not be discarded either, because a
//! pairing that could not be revoked leaves inconsistent peer state behind.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_contracts::{
    PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow, PeerRepository,
};
use std::sync::Arc;

/// A repository whose pairing write succeeds but whose inbound-token bind
/// always fails, so the contract's compensating revoke runs.
#[derive(Clone)]
struct HalfPairedPeer {
    revoke_fails: bool,
}

#[async_trait]
impl PeerRepository for HalfPairedPeer {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn PeerRepository> {
        Arc::new(self.clone())
    }

    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> Result<PeerIdentityRow> {
        Ok(PeerIdentityRow {
            id: fingerprint.to_string(),
            agent_id: None,
            name: name.to_string(),
            addresses: addresses.join(","),
            transport_state: "unavailable".to_string(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: None,
        })
    }

    async fn peer_identity(&self, _fingerprint: &str) -> Result<Option<PeerIdentityRow>> {
        Ok(None)
    }

    async fn list_peer_identities(&self, _limit: usize) -> Result<Vec<PeerIdentityRow>> {
        Ok(Vec::new())
    }

    async fn create_peer_invite(
        &self,
        _suggested_name: &str,
        _created_by: Option<&str>,
        _ttl_secs: i64,
    ) -> Result<PeerInviteRow> {
        Err(PhoenixError::Unavailable(
            "peer invites are not part of this probe".into(),
        ))
    }

    async fn accept_peer_invite(
        &self,
        _code: &str,
        _peer_id: &str,
        _peer_name: &str,
    ) -> Result<(PeerInviteRow, PeerPairingRow)> {
        Err(PhoenixError::Unavailable(
            "peer invites are not part of this probe".into(),
        ))
    }

    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> Result<PeerPairingRow> {
        Ok(PeerPairingRow {
            peer_id: peer_id.to_string(),
            state: "paired".to_string(),
            scope: scope.to_string(),
            hide_from_ui,
            paired_at: "2026-01-01T00:00:00Z".to_string(),
            revoked_at: None,
        })
    }

    async fn peer_pairing(&self, _peer_id: &str) -> Result<Option<PeerPairingRow>> {
        Ok(None)
    }

    async fn list_peer_pairings(&self) -> Result<Vec<PeerPairingRow>> {
        Ok(Vec::new())
    }

    async fn revoke_peer_pairing(&self, _peer_id: &str) -> Result<bool> {
        if self.revoke_fails {
            return Err(PhoenixError::Storage(
                "injected pairing revoke failure".into(),
            ));
        }
        Ok(true)
    }

    async fn bind_peer_inbound_token(&self, _peer_id: &str, _token: &str) -> Result<()> {
        Err(PhoenixError::Storage(
            "injected inbound token bind failure".into(),
        ))
    }

    async fn record_peer_receipt(
        &self,
        _message_id: &str,
        _to_peer_id: &str,
        _state: &str,
        _detail: Option<&str>,
    ) -> Result<PeerReceiptRow> {
        Err(PhoenixError::Unavailable(
            "peer receipts are not part of this probe".into(),
        ))
    }

    async fn peer_receipt(
        &self,
        _message_id: &str,
        _to_peer_id: &str,
    ) -> Result<Option<PeerReceiptRow>> {
        Ok(None)
    }
}

async fn establish(revoke_fails: bool) -> PhoenixError {
    HalfPairedPeer { revoke_fails }
        .establish_outbound_pairing(
            "peer-1",
            "Peer One",
            &[],
            "full",
            false,
            "0123456789abcdef",
            "owner-1",
        )
        .await
        .expect_err("a pairing that failed after the pairing write must not report success")
}

#[tokio::test]
async fn revoking_a_peer_pairing_propagates_failures() {
    // Cleanup succeeded: the cause of the failure is returned unchanged.
    let error = establish(false).await;
    assert_eq!(
        error.to_string(),
        "storage error: injected inbound token bind failure"
    );

    // Cleanup failed: both failures reach the caller instead of the revoke
    // being discarded.
    let error = establish(true).await;
    let message = error.to_string();
    assert!(
        message.contains("injected inbound token bind failure"),
        "{message}"
    );
    assert!(
        message.contains("injected pairing revoke failure"),
        "{message}"
    );
}
