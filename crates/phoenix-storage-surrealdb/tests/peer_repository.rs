use phoenix_storage::{
    peers::{SCOPE_FULL, SCOPE_TRANSCRIPT},
    PeerRepository,
};
use phoenix_storage_surrealdb::{SurrealPeerRepository, SurrealRepositories};

#[tokio::test]
async fn peer_records_are_owner_scoped_and_preserve_invite_pairing_receipt_lifecycle() {
    let installation = SurrealRepositories::open_in_memory("bootstrap")
        .await
        .unwrap();
    let owner_a = SurrealPeerRepository::new(installation.core.clone(), "owner-a");
    let owner_b = SurrealPeerRepository::new(installation.core.clone(), "owner-b");
    let owner_pipe_a = SurrealPeerRepository::new(installation.core.clone(), "tenant|peer");
    let owner_pipe_b = SurrealPeerRepository::new(installation.core.clone(), "tenant");

    let local = owner_a
        .upsert_peer_identity("local-fp", "Local", &[])
        .await
        .unwrap();
    assert_eq!(local.transport_state, "unavailable");
    owner_a
        .upsert_peer_identity("remote-fp", "Remote", &["tcp://127.0.0.1:4000".into()])
        .await
        .unwrap();
    assert_eq!(owner_b.list_peer_identities(100).await.unwrap().len(), 0);
    owner_pipe_a
        .upsert_peer_identity("x", "A", &[])
        .await
        .unwrap();
    owner_pipe_b
        .upsert_peer_identity("peer|x", "B", &[])
        .await
        .unwrap();
    assert_eq!(
        owner_pipe_a.peer_identity("x").await.unwrap().unwrap().name,
        "A"
    );
    assert_eq!(
        owner_pipe_b
            .peer_identity("peer|x")
            .await
            .unwrap()
            .unwrap()
            .name,
        "B"
    );

    let invite = owner_a
        .create_peer_invite("Remote", None, 3600)
        .await
        .unwrap();
    assert_eq!(invite.state, "open");
    let (accepted, pairing) = owner_a
        .accept_peer_invite(&invite.code, "accepted-peer", "Accepted")
        .await
        .unwrap();
    assert_eq!(accepted.state, "accepted");
    assert_eq!(pairing.scope, SCOPE_TRANSCRIPT);
    assert!(owner_a
        .accept_peer_invite(&invite.code, "second-peer", "Second")
        .await
        .is_err());

    let updated = owner_a
        .pair_with_peer("remote-fp", SCOPE_FULL, true)
        .await
        .unwrap();
    assert_eq!(updated.scope, SCOPE_FULL);
    assert!(updated.hide_from_ui);
    assert!(owner_b.peer_pairing("remote-fp").await.unwrap().is_none());

    let receipt = owner_a
        .record_peer_receipt("message-1", "remote-fp", "sent", None)
        .await
        .unwrap();
    let read = owner_a
        .record_peer_receipt("message-1", "remote-fp", "read", Some("seen"))
        .await
        .unwrap();
    assert_eq!(read.id, receipt.id);
    assert_eq!(read.state, "read");
    assert_eq!(
        owner_b
            .peer_receipt("message-1", "remote-fp")
            .await
            .unwrap(),
        None
    );
    assert!(owner_a.revoke_peer_pairing("remote-fp").await.unwrap());
    assert_eq!(
        owner_a
            .peer_pairing("remote-fp")
            .await
            .unwrap()
            .unwrap()
            .state,
        "revoked"
    );
}
