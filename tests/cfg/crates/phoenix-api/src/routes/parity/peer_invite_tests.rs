// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\peer_invite.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage_surrealdb::SurrealRepositories;

    #[test]
    fn full_and_address_only_invites_round_trip_without_leaking_secret() {
        let full = InviteClaims {
            agent_id: "phoenix.local:1".into(),
            url: "https://phoenix.example/api".into(),
            websocket_url: Some("wss://phoenix.example/api/peer-network/ws".into()),
            name: Some("Phoenix & Alpha".into()),
            expires_at: Some(1_800_000_000),
            epoch: Some(7),
            pairing_code: Some("secret-code-0123456789".into()),
        };
        let full_uri = build(&full, true).unwrap();
        let decoded = parse(&full_uri).unwrap();
        assert_eq!(decoded, full);

        let public_uri = build(&full, false).unwrap();
        let public = parse(&public_uri).unwrap();
        assert_eq!(public.epoch, None);
        assert_eq!(public.pairing_code, None);
        assert!(!public_uri.contains("secret-code"));
    }

    #[test]
    fn invite_parser_rejects_duplicate_unknown_and_bad_fields() {
        let base = "alpha://connect?v=1&a=alpha-1&u=https%3A%2F%2Falpha.example";
        assert!(parse(&format!("{base}&a=alpha-2")).is_err());
        assert!(parse(&format!("{base}&future=1")).is_err());
        assert!(parse(&format!("{base}&n=bad%2name")).is_err());
        assert!(parse("alpha://connect?v=2&a=alpha-1&u=https%3A%2F%2Falpha.example").is_err());
    }

    #[tokio::test]
    async fn durable_epoch_watermark_rejects_replay_and_advances_after_remote_epoch() {
        let repositories = SurrealRepositories::open_in_memory("bootstrap").await.unwrap();
        let ledger = repositories.capability_ledger.scoped_to(phoenix_storage::peers::NETWORK_OWNER);
        assert_eq!(next_epoch(ledger.as_ref()).await.unwrap(), 1);
        assert!(consume_epoch(ledger.as_ref(), 1).await.unwrap());
        assert!(!consume_epoch(ledger.as_ref(), 1).await.unwrap());
        assert!(consume_epoch(ledger.as_ref(), 9).await.unwrap());
        assert!(!consume_epoch(ledger.as_ref(), 8).await.unwrap());
        assert_eq!(next_epoch(ledger.as_ref()).await.unwrap(), 10);
    }
