// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\outcome.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_run_with_a_result_is_delivered() {
        let outcome = StructuredOutcome::result("three open commitments");
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Delivered);
        assert!(decision.disposition.dispatched_transport());
        assert!(decision.disposition.reserved_delivery());
        assert_eq!(decision.text.as_deref(), Some("three open commitments"));
    }

    #[test]
    fn a_run_with_nothing_to_report_is_suppressed() {
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Suppressed);
        assert!(
            !decision.disposition.dispatched_transport(),
            "a suppressed run must not dispatch a transport"
        );
        assert!(
            !decision.disposition.reserved_delivery(),
            "a suppressed run must not reserve a delivery, or a replay pushes a \
             notification the original occurrence deliberately did not"
        );
    }

    #[test]
    fn a_failed_run_is_never_suppressed() {
        // A silent failure is the failure mode this design exists to prevent.
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, true, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Failed);
        assert!(
            decision.disposition.dispatched_transport(),
            "a failure must reach somebody"
        );
    }

    #[test]
    fn a_cancelled_run_is_not_suppressed() {
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, false, true);
        assert_eq!(decision.disposition, DeliveryDisposition::Cancelled);
    }

    #[test]
    fn the_sentinel_is_a_value_and_not_a_phrase() {
        // A run whose prose happens to contain the words does not silence itself.
        let outcome = StructuredOutcome::result("There is nothing to report today.");
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Delivered);
        assert!(decision.text.is_some());
    }

    #[test]
    fn a_suppressed_run_may_still_carry_the_contract_text() {
        let outcome = StructuredOutcome::NothingToReport {
            text: Some("No open commitments.".to_string()),
        };
        assert!(outcome.is_nothing_to_report());
        assert_eq!(outcome.delivered_text(), Some("No open commitments."));
        // The text is available for the run history, but it is not delivered.
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Suppressed);
        assert!(decision.text.is_none());
    }
