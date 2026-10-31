// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\lease.rs
// original inline module name: tests

    use super::*;
    use crate::origin::Origin;

    fn store_with_lease() -> (LeaseStore, String) {
        let store = LeaseStore::new();
        let id = "lease-1".to_string();
        store.issue(
            id.clone(),
            "shell_exec",
            "fingerprint-abc",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        );
        (store, id)
    }

    #[test]
    fn a_lease_walks_the_lifecycle() {
        let (store, id) = store_with_lease();
        assert_eq!(store.get(&id).unwrap().state, LeaseState::Active);
        assert_eq!(store.claim(&id).unwrap().state, LeaseState::Claimed);
        assert_eq!(
            store.begin_dispatch(&id).unwrap().state,
            LeaseState::Dispatching
        );
        assert_eq!(store.consume(&id).unwrap().state, LeaseState::Consumed);
    }

    #[test]
    fn only_one_caller_can_claim_a_lease() {
        let (store, id) = store_with_lease();
        assert!(store.claim(&id).is_ok());
        // The second claim loses the compare-and-set.
        assert!(matches!(
            store.claim(&id),
            Err(LeaseError::AlreadyClaimed(_)) | Err(LeaseError::InvalidTransition(_, _))
        ));
    }

    #[test]
    fn a_consumed_lease_cannot_be_claimed_again() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        store.begin_dispatch(&id).unwrap();
        store.consume(&id).unwrap();
        assert!(store.claim(&id).is_err());
        assert!(store.consume(&id).is_err());
    }

    #[test]
    fn an_aborted_dispatch_keeps_the_approval_so_a_human_is_not_asked_twice() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        store.begin_dispatch(&id).unwrap();
        // The dispatch was blocked on an authentication step.
        let lease = store.abort_dispatch(&id).unwrap();
        assert_eq!(lease.state, LeaseState::Claimed);
        // The same caller can carry on without a new approval.
        assert!(store.begin_dispatch(&id).is_ok());
    }

    #[test]
    fn an_aborted_claim_returns_the_lease_to_the_pool() {
        let (store, id) = store_with_lease();
        store.claim(&id).unwrap();
        assert_eq!(store.abort_claim(&id).unwrap().state, LeaseState::Active);
        assert!(store.claim(&id).is_ok());
    }

    #[test]
    fn a_lease_covers_only_the_call_it_was_issued_for() {
        let (store, id) = store_with_lease();
        assert!(store.covers(&id, "fingerprint-abc"));
        assert!(!store.covers(&id, "fingerprint-xyz"));
        assert!(!store.covers("no-such-lease", "fingerprint-abc"));
    }

    #[test]
    fn a_transition_out_of_order_is_refused() {
        let (store, id) = store_with_lease();
        // Dispatching before claiming is not a legal transition.
        assert!(store.begin_dispatch(&id).is_err());
        assert!(store.consume(&id).is_err());
    }
