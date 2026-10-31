// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\peer_repository.rs
// original inline module name: peer_bearer_surreal_tests

    use super::{Pairing, SurrealPeerRepository, ENCRYPTED_PEER_BEARER_PREFIX};
    use crate::{engine::value, SurrealRepositories};
    use phoenix_storage::{peers::NETWORK_OWNER, PeerRepository};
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
