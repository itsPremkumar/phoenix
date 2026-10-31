// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sanitization\src\redact.rs
// original inline module name: bare_token_tests

    use super::*;

    #[test]
    fn every_known_prefix_is_masked_as_a_bare_word() {
        let body = "Z7qX4mNb2Vc9Lk3PwR8t";
        let mut tokens: Vec<String> = SECRET_TOKEN_PREFIXES
            .iter()
            .chain(CREDENTIAL_VALUE_PREFIXES)
            .chain(BARE_OPAQUE_TOKEN_PREFIXES)
            .filter(|prefix| !matches!(**prefix, "AKIA" | "ASIA"))
            .map(|prefix| format!("{prefix}{body}"))
            .collect();
        tokens.push(["AKIA", "Z7QX4MNB2VC9LK3P"].concat());
        tokens.push(["ASIA", "Z7QX4MNB2VC9LK3P"].concat());
        tokens.push(["eyJhbGciOiJIUzI1NiJ9", ".eyJzdWIiOiIxIn0", ".c2lnbmF0dXJl"].concat());
        for token in tokens {
            let out = redact_secrets(&format!("request failed: {token} rejected"));
            assert_eq!(out, "request failed: [redacted] rejected", "{token}");
        }
