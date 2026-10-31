// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\messaging.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_refusal_is_never_delivered() {
        let policy = MessagingPolicy {
            inbound: InboundPolicy::Refuse,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-b",
        );
        assert!(matches!(disposition, MessageDisposition::Refuse { .. }));
    }

    #[test]
    fn a_message_between_two_normal_sessions_is_delivered() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-b",
        );
        assert!(disposition.is_delivered());
    }

    #[test]
    fn a_bypass_session_holds_what_it_receives() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::BypassPermissions,
            "machine-a",
        );
        assert!(disposition.is_held());
    }

    #[test]
    fn a_bypass_sender_is_not_asking_a_favour() {
        let policy = MessagingPolicy::default();
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::BypassPermissions,
            "machine-a",
            SessionMode::BypassPermissions,
            "machine-a",
        );
        assert!(disposition.is_delivered());
    }

    #[test]
    fn a_held_message_carries_the_expiry() {
        let policy = MessagingPolicy {
            inbound: InboundPolicy::Ask,
            dialog_expiry_minutes: 5,
            ..MessagingPolicy::default()
        };
        let disposition = evaluate_delivery(
            &policy,
            SessionMode::Default,
            "machine-a",
            SessionMode::Default,
            "machine-a",
        );
        match disposition {
            MessageDisposition::Hold {
                expires_in_secs, ..
            } => assert_eq!(expires_in_secs, 300),
            other => assert!(
                matches!(other, MessageDisposition::Hold { .. }),
                "expected a hold, got {other:?}"
            ),
        }
