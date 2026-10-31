// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\evidence.rs
// original inline module name: tests

    use super::*;
    use crate::trust::{EffectiveTrustClass, HostTrustPolicy, PolicySource};

    fn authority() -> MintAuthority {
        let mut policy = HostTrustPolicy::new();
        policy.assign(
            "trusted",
            EffectiveTrustClass::FirstParty,
            PolicySource::AdminConfig,
        );
        MintAuthority::from_host_config(&policy, true).expect("the host is configured")
    }

    #[test]
    fn a_trusted_request_can_be_minted_with_the_host_authority() {
        let request = TrustedInboundRequest::mint(
            &authority(),
            "req-1",
            "automation.fire",
            Origin::Automation,
            Some("user-1".to_string()),
            "{}",
        );
        assert_eq!(request.id, "req-1");
        assert!(accept_trusted(&request).is_ok());
    }

    #[test]
    fn there_is_no_authority_without_a_configured_host() {
        let policy = HostTrustPolicy::new();
        assert!(MintAuthority::from_host_config(&policy, false).is_none());
        // A host that is marked configured but has classified nothing has not earned
        // the authority either: an empty policy is not a configuration.
        assert!(MintAuthority::from_host_config(&policy, true).is_none());
    }

    #[test]
    fn an_untrusted_request_is_a_different_type_and_cannot_be_minted() {
        // The untrusted request is buildable by anyone, which is the point: it is the
        // only kind an outside caller can produce.
        let request =
            UntrustedInboundRequest::new("req-2", "webhook.receive", Origin::Product, None, "{}");
        assert_eq!(request.capability, "webhook.receive");
        // A trusted path takes a trusted request, so an untrusted one does not fit.
        // The compiler enforces this: there is no conversion.
    }

    #[test]
    fn a_trusted_request_without_an_identifier_is_refused() {
        let request = TrustedInboundRequest::mint(
            &authority(),
            "  ",
            "automation.fire",
            Origin::Automation,
            None,
            "{}",
        );
        assert!(accept_trusted(&request).is_err());
    }
