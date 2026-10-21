//! Signed bearer tokens for sessions and personal access tokens.
//!
//! The wire format is `phx1.<base64url(payload)>.<base64url(HMAC-SHA256(key, "phx1."+payload))>`.
//! The signature is compared in constant time. The payload is authenticated but **not encrypted**:
//! it must not contain secrets.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

/// Version prefix of the token format.
const TOKEN_PREFIX: &str = "phx1";

/// Token failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("token is malformed")]
    Malformed,
    #[error("token signature is invalid")]
    BadSignature,
    #[error("token has expired")]
    Expired,
    #[error("token is not valid yet")]
    NotYetValid,
    #[error("token payload is invalid: {0}")]
    Payload(String),
}

/// What a token authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// A browser session.
    Session,
    /// A personal access token.
    PersonalAccessToken,
}

/// The authenticated claims carried by a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenClaims {
    /// Subject: the user identifier.
    pub sub: String,
    /// What the token authenticates.
    pub kind: TokenKind,
    /// Issued-at, seconds since the Unix epoch.
    pub iat: i64,
    /// Expiry, seconds since the Unix epoch.
    pub exp: i64,
    /// Unique token identifier, used to revoke a single token.
    pub jti: String,
    /// Roles granted by the token. A personal access token inherits the user's roles.
    #[serde(default)]
    pub roles: Vec<String>,
    /// Scope names attached to a personal access token.
    #[serde(default)]
    pub scopes: Vec<String>,
}

impl TokenClaims {
    /// Whether the claim set is valid at the given instant.
    pub fn is_valid_at(&self, now: i64) -> Result<(), TokenError> {
        if self.iat > now + 60 {
            return Err(TokenError::NotYetValid);
        }
        if self.exp <= now {
            return Err(TokenError::Expired);
        }
        Ok(())
    }
}

/// Sign a claim set, producing a compact token.
pub fn sign(claims: &TokenClaims, key: &[u8]) -> Result<String, TokenError> {
    if key.is_empty() {
        return Err(TokenError::Payload("signing key is empty".into()));
    }
    let payload =
        serde_json::to_vec(claims).map_err(|error| TokenError::Payload(error.to_string()))?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(&payload);
    let signed = format!("{TOKEN_PREFIX}.{payload_b64}");
    let signature = compute_signature(key, &signed);
    Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// Verify a token and return its claims.
///
/// The signature is checked before the payload is parsed, so an attacker cannot learn anything
/// from a forged token's contents.
pub fn verify(token: &str, key: &[u8], now: i64) -> Result<TokenClaims, TokenError> {
    if key.is_empty() {
        return Err(TokenError::Payload("signing key is empty".into()));
    }
    let mut parts = token.split('.');
    let prefix = parts.next().ok_or(TokenError::Malformed)?;
    let payload_b64 = parts.next().ok_or(TokenError::Malformed)?;
    let signature_b64 = parts.next().ok_or(TokenError::Malformed)?;
    if parts.next().is_some() {
        return Err(TokenError::Malformed);
    }
    if prefix != TOKEN_PREFIX {
        return Err(TokenError::Malformed);
    }
    let expected = compute_signature(key, &format!("{TOKEN_PREFIX}.{payload_b64}"));
    let provided = URL_SAFE_NO_PAD
        .decode(signature_b64)
        .map_err(|_| TokenError::Malformed)?;
    if provided.len() != expected.len()
        || !bool::from(provided.as_slice().ct_eq(expected.as_slice()))
    {
        return Err(TokenError::BadSignature);
    }
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| TokenError::Malformed)?;
    let claims: TokenClaims =
        serde_json::from_slice(&payload).map_err(|error| TokenError::Payload(error.to_string()))?;
    claims.is_valid_at(now)?;
    Ok(claims)
}

fn compute_signature(key: &[u8], message: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// Generate a cryptographically random key suitable for signing.
pub fn generate_signing_key() -> String {
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Hash a token for storage.
///
/// Only the hash is stored, so a database leak does not hand out usable credentials.
pub fn hash_token(token: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(b"phoenix-token-lookup-v1")
        .expect("HMAC accepts keys of any length");
    mac.update(token.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

/// Current time as seconds since the Unix epoch.
pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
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
}
