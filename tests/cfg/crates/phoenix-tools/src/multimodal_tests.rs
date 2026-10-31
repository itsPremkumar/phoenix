// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\multimodal.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_tools_are_advertised_with_a_bounded_risk() {
        for spec in [transcribe_spec(), synthesize_spec(), browser_spec()] {
            assert!(spec.risk >= RiskLevel::External);
            assert!(spec.timeout_ms > 0);
        }
    }
