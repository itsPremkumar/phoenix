//! Actionable, secret-free provider diagnostics shared by the API and browser run journal.

use phoenix_core::PhoenixError;
use phoenix_security::Redactor;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct PublicDiagnostic {
    pub code: &'static str,
    pub message: String,
    pub remediation: &'static str,
    pub retryable: bool,
    pub provider: Option<String>,
    pub upstream_status: Option<u16>,
    pub request_id: Option<String>,
    pub retry_after_ms: Option<u64>,
}

impl PublicDiagnostic {
    pub fn from_error(error: &PhoenixError, redactor: &Redactor) -> Self {
        let message = redactor.redact(&error.public_message());
        let lower = message.to_ascii_lowercase();
        let (provider, status) = match error {
            PhoenixError::Provider {
                provider, status, ..
            } => (Some(provider.clone()), *status),
            PhoenixError::RateLimited { provider, .. } => (Some(provider.clone()), Some(429)),
            _ => (None, None),
        };
        // Gateways use the same HTTP status for distinct limits. Preserve the distinction:
        // changing a local key cap cannot replenish an upstream provider's shared pool.
        let run_capacity_refusal = matches!(
            error,
            PhoenixError::RateLimited { provider, .. }
                if provider == "gateway_run_capacity_exhausted"
        );
        let (code, remediation, retryable) = if run_capacity_refusal {
            ("gateway_run_capacity_exhausted", "Wait for an Agent run slot to become available, then retry. Phoenix did not start this run.", true)
        } else if lower.contains("budget pool quota") {
            ("provider_pool_exhausted", "The provider's shared budget pool is exhausted. Select another configured model or ask the provider to restore capacity; changing your API-key quota will not replenish it.", false)
        } else if lower.contains("token quota is not enough")
            || lower.contains("pre_consume_token_quota_failed")
        {
            ("api_key_quota", "Check this API key's remaining quota in the provider console. Its limit is separate from the account balance. A smaller output limit can reduce the request's reservation.", false)
        } else if status == Some(402)
            || lower.contains("insufficient_user_quota")
            || lower.contains("insufficient balance")
        {
            ("account_quota", "Check the provider account's credits and the selected model's allowance. Select another configured model if that allowance is exhausted.", false)
        } else if matches!(status, Some(401) | Some(403)) {
            ("provider_auth", "Check the provider credential, model permissions, and API-key restrictions. Do not paste the key into a chat or diagnostic report.", false)
        } else if status == Some(429) {
            ("rate_limit", "Wait for the provider's retry delay or select another configured model. A rate limit is not an invalid API key.", true)
        } else if lower.contains("chat/completions") && lower.contains("responses") {
            ("wire_api_mismatch", "This model requires the Responses API. Configure its Phoenix provider with wire_api = \"responses\" rather than chat_completions.", false)
        } else {
            match error {
                PhoenixError::ApprovalRequired { .. } => ("approval_required", "Review the exact tool call in the approval inbox, then approve or deny it and resume the same run.", false),
                PhoenixError::Config(_) => ("configuration", "Check the configured default model and provider. Select an available configured model before starting a turn.", false),
                PhoenixError::Invalid(_) => ("invalid_request", "Correct the request or select a configured model. Retrying the same invalid request will not help.", false),
                PhoenixError::Timeout(_) => ("timeout", "The provider did not finish before the deadline. Inspect the run before starting new work; tools with unknown outcomes must not be repeated blindly.", true),
                PhoenixError::BudgetExhausted(_) => ("run_budget", "This run reached its configured resource budget. Review the work and adjust the budget deliberately before starting another run.", false),
                PhoenixError::Cancelled => ("cancelled", "The run was stopped. Review any committed file changes before starting another turn.", false),
                PhoenixError::PermissionDenied(_) => ("permission_denied", "Your account or the current tool policy does not permit this action. Ask the operator to review the policy rather than retrying it.", false),
                PhoenixError::Unavailable(_) => ("provider_unavailable", "The provider is unavailable or quarantined. Select another configured model or retry later; reconnection only watches the existing run.", true),
                _ => ("request_failed", "Inspect the run's progress and provider response. If the problem persists, share the request ID with the provider, without credentials.", error.is_retryable()),
            }
        };
        let request_id = lower
            .find("request id:")
            .map(|start| {
                message[start + "request id:".len()..]
                    .split([')', '\n', '"'])
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(128)
                    .collect::<String>()
            })
            .filter(|id| !id.is_empty());
        Self {
            code,
            message,
            remediation,
            retryable,
            provider,
            upstream_status: status,
            request_id,
            retry_after_ms: error
                .retry_after()
                .map(|delay| delay.as_millis().min(u64::MAX as u128) as u64),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_quota_and_upstream_pool_are_distinct() {
        let redactor = Redactor::new();
        let key = PhoenixError::provider_status(
            "gateway",
            "token quota is not enough (request id: req-123)",
            403,
        );
        let pool =
            PhoenixError::provider_status("gateway", "Budget pool quota has been exhausted", 402);
        assert_eq!(
            PublicDiagnostic::from_error(&key, &redactor).code,
            "api_key_quota"
        );
        assert_eq!(
            PublicDiagnostic::from_error(&key, &redactor)
                .request_id
                .as_deref(),
            Some("req-123")
        );
        assert_eq!(
            PublicDiagnostic::from_error(&pool, &redactor).code,
            "provider_pool_exhausted"
        );
    }

    #[test]
    fn diagnostic_masks_known_credentials() {
        let key = "not-a-standard-key-but-private";
        let error = PhoenixError::provider_status("gateway", format!("invalid key: {key}"), 401);
        let diagnostic =
            PublicDiagnostic::from_error(&error, &Redactor::new().with_secrets(&[key]));
        assert!(!diagnostic.message.contains(key));
        assert_eq!(diagnostic.code, "provider_auth");
        assert!(!diagnostic.retryable);
    }

    #[test]
    fn phoenix_run_capacity_has_a_distinct_retryable_contract() {
        let error = PhoenixError::RateLimited {
            provider: "gateway_run_capacity_exhausted".into(),
            retry_after_ms: 1_000,
        };
        let diagnostic = PublicDiagnostic::from_error(&error, &Redactor::new());
        assert_eq!(diagnostic.code, "gateway_run_capacity_exhausted");
        assert_eq!(diagnostic.retry_after_ms, Some(1_000));
        assert!(diagnostic.retryable);
    }
}
