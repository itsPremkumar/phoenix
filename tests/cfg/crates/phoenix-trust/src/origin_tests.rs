// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\origin.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_unclassified_capability_is_forbidden_at_every_origin() {
        let matrix = OriginGateMatrix::new();
        for origin in Origin::all() {
            assert!(
                matrix.requirement("shell_exec", origin).is_forbidden(),
                "{origin:?} should forbid an unclassified capability"
            );
            assert!(!matrix.is_permitted("shell_exec", origin));
        }
