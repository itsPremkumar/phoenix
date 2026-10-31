// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-acp\src\error.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_error_codes_are_the_standard_ones() {
        assert_eq!(code::PARSE_ERROR, -32700);
        assert_eq!(code::METHOD_NOT_FOUND, -32601);
    }

    #[test]
    fn an_unknown_method_names_itself() {
        let error = AcpError::method_not_found("session/nope");
        assert!(error.message.contains("session/nope"));
    }
