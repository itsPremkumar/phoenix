// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\peer_github.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn repository_and_relative_path_validation_reject_traversal() {
        assert!(valid_repository("phoenix-network/peers"));
        for invalid in ["", "owner", "owner/repo/extra", "../repo/name", "owner/.."] {
            assert!(!valid_repository(invalid), "{invalid} must be rejected");
        }
        assert!(safe_relative_path(".alpha-network/peers").is_ok());
        for invalid in ["", "/absolute/path", "peers/../secrets", "C:/secrets"] {
            assert!(safe_relative_path(invalid).is_err(), "{invalid} must be rejected");
        }
