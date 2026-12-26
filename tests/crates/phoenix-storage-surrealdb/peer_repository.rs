use phoenix_storage_surrealdb::{
    peers::{SCOPE_FULL, SCOPE_TRANSCRIPT},
    PeerRepository,
};
use phoenix_storage_surrealdb::{SurrealPeerRepository, SurrealRepositories};

fn ensure_peer_credential_key() {
    static SET_KEY: std::sync::Once = std::sync::Once::new();
    SET_KEY.call_once(|| {
        // Fixed test-only material: never use this key outside ephemeral test stores.
        std::env::set_var(
            "PHOENIX_CREDENTIAL_KEY",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        );
    });
}

#[tokio::test]
async fn peer_records_are_owner_scoped_and_preserve_invite_pairing_receipt_lifecycle() {
    let installation = SurrealRepositories::open_isolated("bootstrap")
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

#[tokio::test]
async fn inbound_bearers_are_hashed_owner_scoped_rotatable_and_revoked() {
    ensure_peer_credential_key();
    let installation = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let owner_a = SurrealPeerRepository::new(installation.core.clone(), "owner-a");
    let owner_b = SurrealPeerRepository::new(installation.core.clone(), "owner-b");
    owner_a
        .upsert_peer_identity("remote-peer", "Remote", &[])
        .await
        .unwrap();
    let invite = owner_a
        .create_peer_invite("Remote", Some("user-123"), 3600)
        .await
        .unwrap();
    owner_a
        .accept_peer_invite(&invite.code, "remote-peer", "Remote")
        .await
        .unwrap();
    assert_eq!(
        owner_a
            .peer_conversation_owner("remote-peer")
            .await
            .unwrap()
            .as_deref(),
        Some("user-123")
    );

    let first = "first-high-entropy-peer-token";
    owner_a
        .bind_peer_inbound_token("remote-peer", first)
        .await
        .unwrap();
    assert_eq!(
        owner_a
            .peer_for_inbound_token(first)
            .await
            .unwrap()
            .as_deref(),
        Some("remote-peer")
    );
    let pairing = owner_a.peer_pairing("remote-peer").await.unwrap().unwrap();
    let pairing_json = serde_json::to_value(pairing).unwrap();
    assert!(pairing_json.get("inbound_token_hash").is_none());
    assert!(pairing_json.get("token").is_none());
    assert_eq!(owner_b.peer_for_inbound_token(first).await.unwrap(), None);

    let rotated = "rotated-high-entropy-peer-token";
    owner_a
        .bind_peer_inbound_token("remote-peer", rotated)
        .await
        .unwrap();
    assert_eq!(owner_a.peer_for_inbound_token(first).await.unwrap(), None);
    assert_eq!(
        owner_a
            .peer_for_inbound_token(rotated)
            .await
            .unwrap()
            .as_deref(),
        Some("remote-peer")
    );

    assert!(owner_a.revoke_peer_pairing("remote-peer").await.unwrap());
    assert_eq!(owner_a.peer_for_inbound_token(rotated).await.unwrap(), None);
    assert!(owner_a
        .bind_peer_inbound_token("remote-peer", first)
        .await
        .is_err());
}

#[tokio::test]
async fn rotating_peer_invite_atomically_expires_prior_open_codes() {
    let installation = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let repository = SurrealPeerRepository::new(installation.core.clone(), "network-owner");
    let previous = repository
        .create_peer_invite("Previous", Some("owner-a"), 3600)
        .await
        .unwrap();

    let rotated = repository
        .rotate_peer_invite("Phoenix", Some("owner-a"), 86_400)
        .await
        .unwrap();
    assert_ne!(rotated.code, previous.code);
    assert_eq!(rotated.state, "open");
    assert!(repository
        .accept_peer_invite(&previous.code, "remote-old", "Old")
        .await
        .is_err());
    let (accepted, pairing) = repository
        .accept_peer_invite(&rotated.code, "remote-new", "New")
        .await
        .unwrap();
    assert_eq!(accepted.state, "accepted");
    assert_eq!(pairing.peer_id, "remote-new");
}

#[tokio::test]
async fn local_installation_identity_is_stable_and_refreshes_addresses() {
    let installation = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let repository = SurrealPeerRepository::new(
        installation.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    );
    let first = repository
        .ensure_local_peer_identity("Phoenix One", &["https://phoenix.example/".into()])
        .await
        .unwrap();
    let second = repository
        .ensure_local_peer_identity("Renamed Phoenix", &["https://phoenix.example/v2".into()])
        .await
        .unwrap();
    assert_eq!(first.id, "__phoenix_local_installation__");
    assert_eq!(second.id, first.id);
    assert!(first.agent_id.as_deref().unwrap().starts_with("phoenix-"));
    assert_eq!(second.agent_id, first.agent_id);
    assert_eq!(second.name, "Phoenix One");
    assert_ne!(second.addresses, first.addresses);
    assert_eq!(second.created_at, first.created_at);
}
