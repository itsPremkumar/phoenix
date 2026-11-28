//! Shared field extraction for the three legacy OAuth token responders.
//!
//! Canonical home for `validate_token_response` (W4). Both `phoenix-agent-ai`
//! and `phoenix-ai-oauth` depend on this crate, so placing the helper here
//! avoids the `agent-ai -> ai-oauth` dependency cycle. Provider-specific error
//! sentences and HTTP handling stay at each login flow; only the shared "which
//! fields, which defaults" decision lives here.

use serde_json::Value;

/// Which legacy flow is being served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenFieldOptions {
    /// xAI reuses the previous refresh token when a refresh response omits it;
    /// Codex and Anthropic require a fresh one.
    pub refresh_fallback: bool,
    /// xAI defaults a missing `expires_in` to 3600 seconds.
    pub default_ttl_seconds: Option<f64>,
    /// xAI rejects whitespace-only tokens; Codex/Anthropic only reject empty.
    pub trim_tokens: bool,
}

impl TokenFieldOptions {
    #[must_use]
    pub const fn codex() -> Self {
        Self {
            refresh_fallback: false,
            default_ttl_seconds: None,
            trim_tokens: false,
        }
    }

    #[must_use]
    pub const fn anthropic() -> Self {
        Self {
            refresh_fallback: false,
            default_ttl_seconds: None,
            trim_tokens: false,
        }
    }

    #[must_use]
    pub const fn xai() -> Self {
        Self {
            refresh_fallback: true,
            default_ttl_seconds: Some(3600.0),
            trim_tokens: true,
        }
    }
}

/// The single field-level failure; call sites wrap it in their existing
/// provider/phase-specific error sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenFieldError {
    AccessToken,
    RefreshToken,
    ExpiresIn,
}

impl TokenFieldError {
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            Self::AccessToken => "access_token",
            Self::RefreshToken => "refresh_token",
            Self::ExpiresIn => "expires_in",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedTokenFields {
    pub access: String,
    pub refresh: String,
    pub ttl_seconds: f64,
}

/// Shared extraction for Codex, Anthropic and xAI token responses.
///
/// `previous_refresh` is only consulted when `refresh_fallback` is enabled;
/// `default_ttl_seconds` only applies when `expires_in` is absent (an explicit
/// zero/negative/non-finite value is never accepted).
#[must_use]
pub fn validate_token_response(
    json: &Value,
    options: TokenFieldOptions,
    previous_refresh: Option<&str>,
) -> Result<ValidatedTokenFields, TokenFieldError> {
    let non_empty = |field: &str| -> Option<&str> {
        json.get(field).and_then(Value::as_str).filter(|value| {
            if options.trim_tokens {
                !value.trim().is_empty()
            } else {
                !value.is_empty()
            }
        })
    };
    let access = non_empty("access_token")
        .ok_or(TokenFieldError::AccessToken)?
        .to_string();

    let refresh = non_empty("refresh_token").map(str::to_string).or_else(|| {
        if options.refresh_fallback {
            previous_refresh
                .filter(|value| !value.trim().is_empty())
                .map(str::to_string)
        } else {
            None
        }
    });
    let refresh = refresh.ok_or(TokenFieldError::RefreshToken)?;

    // The default applies only when the field is *absent* — a present but
    // malformed/zero lifetime must never be repaired by a default.
    let ttl_seconds = json
        .get("expires_in")
        .and_then(Value::as_f64)
        .or_else(|| {
            if json.get("expires_in").is_none() {
                options.default_ttl_seconds
            } else {
                None
            }
        })
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .ok_or(TokenFieldError::ExpiresIn)?;

    Ok(ValidatedTokenFields {
        access,
        refresh,
        ttl_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_and_anthropic_share_the_strict_field_rules() {
        for options in [TokenFieldOptions::codex(), TokenFieldOptions::anthropic()] {
            let fields = validate_token_response(
                &json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600}),
                options,
                None,
            )
            .unwrap();
            assert_eq!(fields.access, "a");
            assert_eq!(fields.refresh, "r");
            assert_eq!(fields.ttl_seconds, 3600.0);

            assert_eq!(
                validate_token_response(
                    &json!({"refresh_token": "r", "expires_in": 1}),
                    options,
                    Some("old")
                ),
                Err(TokenFieldError::AccessToken)
            );
            assert_eq!(
                validate_token_response(
                    &json!({"access_token": "a", "expires_in": 1}),
                    options,
                    Some("old")
                ),
                Err(TokenFieldError::RefreshToken),
                "the strict flows never fall back to a previous refresh token"
            );
            for ttl in [json!(0), json!(-1), json!(null), json!("3600")] {
                assert_eq!(
                    validate_token_response(
                        &json!({"access_token": "a", "refresh_token": "r", "expires_in": ttl}),
                        options,
                        None,
                    ),
                    Err(TokenFieldError::ExpiresIn)
                );
            }
        }
    }

    #[test]
    fn xai_keeps_refresh_fallback_and_the_ttl_default_as_options() {
        let fields = validate_token_response(
            &json!({"access_token": "grok-access"}),
            TokenFieldOptions::xai(),
            Some("grok-old"),
        )
        .unwrap();
        assert_eq!(fields.access, "grok-access");
        assert_eq!(fields.refresh, "grok-old");
        assert_eq!(fields.ttl_seconds, 3600.0);

        let fields = validate_token_response(
            &json!({"access_token": "grok", "refresh_token": "fresh", "expires_in": 600}),
            TokenFieldOptions::xai(),
            Some("old"),
        )
        .unwrap();
        assert_eq!(fields.refresh, "fresh");
        assert_eq!(fields.ttl_seconds, 600.0);

        assert_eq!(
            validate_token_response(
                &json!({"access_token": "grok"}),
                TokenFieldOptions::xai(),
                None,
            ),
            Err(TokenFieldError::RefreshToken)
        );
        assert_eq!(
            validate_token_response(
                &json!({"access_token": "  ", "refresh_token": "r", "expires_in": 1}),
                TokenFieldOptions::xai(),
                None,
            ),
            Err(TokenFieldError::AccessToken),
            "xAI trims tokens; the strict flows do not"
        );
        assert!(validate_token_response(
            &json!({"access_token": "  ", "refresh_token": "r", "expires_in": 1}),
            TokenFieldOptions::codex(),
            None,
        )
        .is_ok());
    }

    #[test]
    fn an_explicit_zero_ttl_is_never_repaired_by_the_xai_default() {
        for ttl in [json!(0), json!(-1), json!(null), json!("3600")] {
            assert_eq!(
                validate_token_response(
                    &json!({"access_token": "grok", "refresh_token": "fresh", "expires_in": ttl}),
                    TokenFieldOptions::xai(),
                    Some("old"),
                ),
                Err(TokenFieldError::ExpiresIn),
                "a present but malformed lifetime must not fall back to 3600"
            );
        }
        assert_eq!(
            validate_token_response(
                &json!({"access_token": "grok"}),
                TokenFieldOptions::xai(),
                Some("old"),
            )
            .unwrap()
            .ttl_seconds,
            3600.0,
            "only an absent lifetime gets the default"
        );
    }

    #[test]
    fn malformed_token_shapes_fail_without_consulting_the_fallback() {
        for options in [TokenFieldOptions::codex(), TokenFieldOptions::anthropic()] {
            assert_eq!(
                validate_token_response(
                    &json!({"access_token": 42, "refresh_token": "r", "expires_in": 1}),
                    options,
                    Some("old")
                ),
                Err(TokenFieldError::AccessToken)
            );
            assert_eq!(
                validate_token_response(
                    &json!({"access_token": "a", "refresh_token": false, "expires_in": 1}),
                    options,
                    Some("old")
                ),
                Err(TokenFieldError::RefreshToken),
                "the strict flows never fall back to a previous refresh token"
            );
            assert_eq!(
                validate_token_response(
                    &json!({"access_token": "a", "refresh_token": "r"}),
                    options,
                    Some("old")
                ),
                Err(TokenFieldError::ExpiresIn),
                "a missing lifetime is not valid for the strict flows"
            );
        }
        assert_eq!(
            validate_token_response(
                &json!({"access_token": 42, "refresh_token": "r", "expires_in": 1}),
                TokenFieldOptions::xai(),
                Some("old")
            ),
            Err(TokenFieldError::AccessToken)
        );
        assert_eq!(
            validate_token_response(
                &json!({"access_token": "a", "refresh_token": false, "expires_in": 1}),
                TokenFieldOptions::xai(),
                None
            ),
            Err(TokenFieldError::RefreshToken),
            "xAI falls back only when no refresh token is present at all"
        );
        assert_eq!(
            validate_token_response(
                &json!({"access_token": "a"}),
                TokenFieldOptions::xai(),
                Some("   ")
            ),
            Err(TokenFieldError::RefreshToken),
            "a whitespace-only fallback is not a usable refresh token"
        );
    }

    #[test]
    fn field_errors_never_carry_the_secret_values() {
        let access_secret = "access-token-super-secret";
        let refresh_secret = "refresh-token-super-secret";
        for (json, error) in [
            (
                json!({"refresh_token": refresh_secret, "expires_in": 1}),
                TokenFieldError::AccessToken,
            ),
            (
                json!({"access_token": access_secret, "expires_in": 1}),
                TokenFieldError::RefreshToken,
            ),
            (
                json!({
                    "access_token": access_secret,
                    "refresh_token": refresh_secret,
                    "expires_in": 0
                }),
                TokenFieldError::ExpiresIn,
            ),
        ] {
            let found = validate_token_response(&json, TokenFieldOptions::codex(), None)
                .expect_err("the field is invalid");
            assert_eq!(found, error);
            assert_eq!(found.field(), error.field());
            let rendered = format!("{:?} {}", found, found.field());
            assert!(!rendered.contains(access_secret), "{rendered}");
            assert!(!rendered.contains(refresh_secret), "{rendered}");
        }
    }
}
