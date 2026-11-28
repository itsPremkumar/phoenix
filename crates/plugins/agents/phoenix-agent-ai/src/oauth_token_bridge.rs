//! One field-extraction helper for the three legacy OAuth token responders.
//!
//! DEPRECATED (W3, master plan §8.3): this is a compatibility bridge for the A
//! stack. The canonical home is `phoenix-model-providers/src/oauth` with
//! `validate_token_response(json, label)`; provider-specific error sentences
//! and HTTP handling stay at each login flow. Only the shared "which fields,
//! which defaults" decision lives here.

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
}
