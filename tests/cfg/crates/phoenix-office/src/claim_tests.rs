// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-office\src\claim.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_claim_is_opened_and_resolved_by_id() {
        let ledger = ClaimLedger::new();
        let id = ledger.begin("ship the release");
        assert!(ledger.has_pending());
        assert_eq!(ledger.pending().len(), 1);
        assert!(ledger.resolve(&id));
        assert!(!ledger.has_pending());
        assert!(!ledger.resolve(&id));
    }

    #[test]
    fn a_write_resolves_the_claim_it_satisfies() {
        let ledger = ClaimLedger::new();
        ledger.begin("Ship the release");
        ledger.begin("book the venue");
        let resolved = ledger.resolve_matching("Ship the release");
        assert_eq!(resolved.len(), 1);
        assert_eq!(ledger.pending().len(), 1);
        assert_eq!(ledger.pending()[0].subject, "book the venue");
    }

    #[test]
    fn the_subject_match_ignores_case_and_spacing() {
        let ledger = ClaimLedger::new();
        ledger.begin("  Ship   The Release ");
        assert_eq!(ledger.resolve_matching("ship the release").len(), 1);
    }

    #[test]
    fn an_unrelated_write_resolves_nothing() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        assert!(ledger.resolve_matching("write a haiku").is_empty());
        assert_eq!(ledger.pending().len(), 1);
    }

    #[test]
    fn a_confirmation_phrase_is_detected() {
        assert!(contains_confirmation("I've captured that commitment."));
        assert!(contains_confirmation("TRACKED it"));
        assert!(contains_confirmation("added to the list"));
        assert!(!contains_confirmation("I will capture it tomorrow"));
        assert!(!contains_confirmation("recaptured the cat"));
    }

    #[test]
    fn a_confirmation_while_a_claim_is_open_is_unfulfilled() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        let pending = ledger.pending();
        let claim = unfulfilled_confirmation("Captured that for you.", &pending);
        assert!(claim.is_some());
        assert_eq!(claim.unwrap().subject, "ship the release");
    }

    #[test]
    fn a_confirmation_with_nothing_pending_is_fine() {
        let pending: Vec<Claim> = Vec::new();
        assert!(unfulfilled_confirmation("Captured that for you.", &pending).is_none());
    }

    #[test]
    fn plain_text_while_a_claim_is_open_is_fine() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        let pending = ledger.pending();
        assert!(unfulfilled_confirmation("Let me look that up first.", &pending).is_none());
    }

    #[test]
    fn clearing_drops_every_open_claim() {
        let ledger = ClaimLedger::new();
        ledger.begin("a");
        ledger.begin("b");
        ledger.clear();
        assert!(!ledger.has_pending());
    }
