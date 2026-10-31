// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-identity\src\password.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn hash_and_verify_round_trip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password(&hash, "correct horse battery staple"));
        assert!(!verify_password(&hash, "correct horse battery stapl"));
    }

    #[test]
    fn hashes_are_salted_and_unique() {
        let first = hash_password("correct horse battery staple").unwrap();
        let second = hash_password("correct horse battery staple").unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn hash_is_never_the_plaintext() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(!hash.contains("correct horse battery staple"));
    }

    #[test]
    fn short_passwords_are_rejected() {
        assert_eq!(validate_password("short"), Err(PasswordError::TooShort));
        assert!(hash_password("short").is_err());
    }

    #[test]
    fn overlong_passwords_are_rejected() {
        let long = "a".repeat(MAX_PASSWORD_LEN + 1);
        assert_eq!(validate_password(&long), Err(PasswordError::TooLong));
    }

    #[test]
    fn malformed_hash_verifies_false() {
        assert!(!verify_password("not-a-phc-string", "whatever"));
    }
