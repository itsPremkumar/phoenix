// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\peer_repository.rs
// original inline module name: peer_bearer_crypto_tests

    use super::{
        decrypt_peer_bearer_with_key, encrypt_peer_bearer_with_key,
        ENCRYPTED_PEER_BEARER_PREFIX,
    };

    #[test]
    fn encrypted_peer_bearer_round_trips_with_matching_pairing_context() {
        let key = [0x5a; 32];
        let envelope = encrypt_peer_bearer_with_key("owner-a", "peer-a", "bearer-token-123456", &key)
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
        let envelope = encrypt_peer_bearer_with_key("owner-a", "peer-a", "bearer-token-123456", &key)
            .expect("encryption should succeed");
        let encoded = envelope
            .strip_prefix(ENCRYPTED_PEER_BEARER_PREFIX)
            .expect("versioned envelope prefix");
        let (nonce, ciphertext) = encoded.split_once(':').expect("nonce and ciphertext");

        assert!(decrypt_peer_bearer_with_key("owner-b", "peer-a", nonce, ciphertext, &key).is_err());
        assert!(decrypt_peer_bearer_with_key("owner-a", "peer-b", nonce, ciphertext, &key).is_err());
        assert!(decrypt_peer_bearer_with_key("owner-a", "peer-a", nonce, ciphertext, &[0x32; 32]).is_err());
    }
