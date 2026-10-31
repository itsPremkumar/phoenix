// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-gateway\src\pairing.rs
// original inline module name: tests

    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_code_is_issued_and_approves_the_user() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let code = store.request("telegram", "user-1", now());
        assert_eq!(code.len(), 8);
        let outcome = store.approve("telegram", "user-1", &code, now());
        assert_eq!(outcome, PairingOutcome::Approved);
        assert!(store.is_paired("telegram", "user-1"));
    }

    #[test]
    fn a_code_uses_only_unambiguous_characters() {
        let mut store = PairingStore::new(PairingPolicy::default());
        for _ in 0..20 {
            let code = store.request("telegram", "user-1", now());
            assert!(code.chars().all(|c| CODE_ALPHABET.contains(&(c as u8))));
            assert!(!code.contains('0'));
            assert!(!code.contains('O'));
            assert!(!code.contains('1'));
            assert!(!code.contains('I'));
            store.decline("telegram", "user-1", now());
        }
    }

    #[test]
    fn a_wrong_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        let outcome = store.approve("telegram", "user-1", "WRONG123", now());
        assert_eq!(outcome, PairingOutcome::WrongCode);
        assert!(!store.is_paired("telegram", "user-1"));
    }

    #[test]
    fn repeated_failures_lock_the_user_out() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        for _ in 0..5 {
            store.approve("telegram", "user-1", "WRONG123", now());
        }
        let outcome = store.approve("telegram", "user-1", "WRONG123", now());
        assert_eq!(outcome, PairingOutcome::LockedOut);
    }

    #[test]
    fn an_expired_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let code = store.request("telegram", "user-1", now());
        let later = now() + chrono::Duration::seconds(2 * 3600);
        let outcome = store.approve("telegram", "user-1", &code, later);
        assert_eq!(outcome, PairingOutcome::Expired);
    }

    #[test]
    fn a_declined_user_is_not_asked_again() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.decline("telegram", "user-1", now());
        let code = store.request("telegram", "user-1", now());
        let outcome = store.approve("telegram", "user-1", &code, now());
        assert_eq!(outcome, PairingOutcome::Declined);
    }

    #[test]
    fn a_request_without_a_code_is_refused() {
        let mut store = PairingStore::new(PairingPolicy::default());
        assert_eq!(
            store.approve("telegram", "user-1", "ANY", now()),
            PairingOutcome::NoRequest
        );
    }

    #[test]
    fn a_second_request_reuses_the_pending_code() {
        let mut store = PairingStore::new(PairingPolicy::default());
        let first = store.request("telegram", "user-1", now());
        let second = store.request("telegram", "user-1", now());
        assert_eq!(first, second);
    }

    #[test]
    fn the_pending_count_is_per_platform() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.request("telegram", "user-2", now());
        store.request("telegram", "user-3", now());
        // The fourth request drops the oldest, so a new user is not blocked forever.
        store.request("telegram", "user-4", now());
        assert_eq!(store.pending().len(), 3);
    }

    #[test]
    fn an_expired_request_is_pruned() {
        let mut store = PairingStore::new(PairingPolicy::default());
        store.request("telegram", "user-1", now());
        store.prune(now() + chrono::Duration::seconds(2 * 3600));
        assert!(store.pending().is_empty());
    }
