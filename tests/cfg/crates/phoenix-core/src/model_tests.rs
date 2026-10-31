// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\model.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn cost_estimation_separates_cached_tokens() {
        let pricing = Pricing {
            input_per_million: 1.0,
            output_per_million: 2.0,
            cached_input_per_million: Some(0.1),
        };
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            cached_input_tokens: Some(500_000),
            ..Default::default()
        };
        // 500k uncached @1 + 500k cached @0.1 + 1M output @2
        let cost = pricing.estimate(&usage).unwrap();
        assert!((cost - (0.5 + 0.05 + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn zero_pricing_is_reported_as_unknown() {
        let pricing = Pricing::default();
        assert!(pricing.estimate(&Usage::default()).is_none());
    }

    #[test]
    fn usage_accumulation_preserves_absent_optionals() {
        let mut a = Usage {
            input_tokens: 1,
            output_tokens: 2,
            ..Default::default()
        };
        a.accumulate(&Usage {
            input_tokens: 3,
            output_tokens: 4,
            ..Default::default()
        });
        assert_eq!(a.input_tokens, 4);
        assert_eq!(a.output_tokens, 6);
        assert!(a.cached_input_tokens.is_none());
    }

    #[test]
    fn capability_defaults_are_not_overclaimed() {
        let caps = Capabilities::default();
        assert_eq!(caps.image_input, CapabilityState::NotVerified);
        assert!(!caps.image_input.is_supported());
    }
