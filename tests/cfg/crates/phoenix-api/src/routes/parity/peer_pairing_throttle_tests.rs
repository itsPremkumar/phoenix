// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\peer_pairing_throttle.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn caller_keys_are_hashed_and_not_reversible() {
        let digest = caller_hash("alpha-agent-42");
        assert_eq!(digest.len(), 64);
        assert!(!digest.contains("alpha-agent-42"));
        assert_eq!(digest, caller_hash("alpha-agent-42"));
    }

    #[test]
    fn windows_reset_attempts_and_failures_but_keep_lockouts() {
        let previous = WindowRecord {
            identity_hash: Some("hashed-id".into()),
            window_started_ms: 1_000,
            attempts: 5,
            failures: 3,
            locked_until_ms: 20_000,
            trips: 2,
            last_touched_ms: 2_000,
        };
        let persisted = LedgerRecord {
            collection: COLLECTION.into(),
            record_id: "caller_00000".into(),
            owner_id: "owner".into(),
            state: "active".into(),
            version: 1,
            body: body(&previous),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let refreshed = state_from(Some(&persisted), Some("hashed-id"), 400_000, 300);
        assert_eq!(refreshed.attempts, 0);
        assert_eq!(refreshed.failures, 0);
        assert_eq!(refreshed.locked_until_ms, previous.locked_until_ms);
        assert_eq!(refreshed.trips, previous.trips);
    }

    #[test]
    fn admission_refuses_locked_and_exhausted_windows() {
        let locked = WindowRecord {
            locked_until_ms: 5_000,
            ..WindowRecord::default()
        };
        assert_eq!(
            evaluate(&locked, 1_000, 5, 300),
            Some(("too many failed pairing attempts".into(), 4))
        );
        let exhausted = WindowRecord {
            window_started_ms: 1_000,
            attempts: 5,
            ..WindowRecord::default()
        };
        assert_eq!(
            evaluate(&exhausted, 2_000, 5, 300),
            Some(("pairing attempt budget exhausted for this window".into(), 299))
        );
    }
