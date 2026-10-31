// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-extensions\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_runtime_trust_order_is_sandboxed_below_first_party() {
        // A first-party extension may do anything a sandboxed one may.
        assert!(RuntimeTrust::FirstParty >= RuntimeTrust::Sandboxed);
        assert!(RuntimeTrust::Sandboxed >= RuntimeTrust::Remote);
    }

    #[test]
    fn each_runtime_maps_to_its_trust() {
        assert_eq!(Runtime::FirstParty.trust(), RuntimeTrust::FirstParty);
        assert_eq!(Runtime::Wasm.trust(), RuntimeTrust::Sandboxed);
        assert_eq!(Runtime::Mcp.trust(), RuntimeTrust::Remote);
    }
