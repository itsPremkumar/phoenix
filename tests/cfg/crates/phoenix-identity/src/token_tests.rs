// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-identity\src\token.rs
// original inline module name: tests

    use super::*;

    fn claims() -> TokenClaims {
        TokenClaims {
            sub: "usr_1234".into(),
            kind: TokenKind::Session,
            iat: 1_000,
            exp: 2_000,
            jti: "ses_abc".into(),
            roles: vec!["operator".into()],
            scopes: vec![],
        }
    }

    #[test]
    fn sign_and_verify_round_trip() {
        let key = generate_signing_key();
        let token = sign(&claims(), key.as_bytes()).unwrap();
        let verified = verify(&token, key.as_bytes(), 1_500).unwrap();
        assert_eq!(verified.sub, "usr_1234");
        assert_eq!(verified.kind, TokenKind::Session);
    }

    #[test]
    fn wrong_key_is_rejected() {
        let token = sign(&claims(), b"key-one").unwrap();
        assert_eq!(
            verify(&token, b"key-two", 1_500).unwrap_err(),
            TokenError::BadSignature
        );
    }

    #[test]
    fn tampered_payload_is_rejected() {
        let key = generate_signing_key();
        let token = sign(&claims(), key.as_bytes()).unwrap();
        let mut parts: Vec<&str> = token.split('.').collect();
        parts[1] = "eyJzdWIiOiJhdHRhY2tlciJ9";
        let tampered = parts.join(".");
        assert!(verify(&tampered, key.as_bytes(), 1_500).is_err());
    }

    #[test]
    fn expired_token_is_rejected() {
        let key = generate_signing_key();
        let token = sign(&claims(), key.as_bytes()).unwrap();
        assert_eq!(
            verify(&token, key.as_bytes(), 2_000).unwrap_err(),
            TokenError::Expired
        );
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        let key = generate_signing_key();
        assert!(verify("", key.as_bytes(), 0).is_err());
        assert!(verify("a.b", key.as_bytes(), 0).is_err());
        assert!(verify("a.b.c.d", key.as_bytes(), 0).is_err());
        assert!(verify("phx2.abc.def", key.as_bytes(), 0).is_err());
    }

    #[test]
    fn empty_key_is_rejected() {
        assert!(sign(&claims(), b"").is_err());
        assert!(verify("phx1.a.b", b"", 0).is_err());
    }

    #[test]
    fn token_hash_is_stable_and_not_the_token() {
        let a = hash_token("secret-token");
        assert_eq!(a, hash_token("secret-token"));
        assert_ne!(a, hash_token("other-token"));
        assert!(!a.contains("secret-token"));
    }
