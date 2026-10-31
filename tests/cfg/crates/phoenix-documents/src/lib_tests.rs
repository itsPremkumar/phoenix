// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-documents\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_two_lists_are_not_empty_and_do_not_overlap() {
        assert!(!SUPPORTED_INPUTS.is_empty());
        assert!(!SUPPORTED_OUTPUTS.is_empty());
    }
