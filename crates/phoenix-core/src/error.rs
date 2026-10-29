//! Error taxonomy shared by every Phoenix crate.
//!
//! The taxonomy exists so that callers can make policy decisions (retry, surface to a human,
//! abort the run) without string matching. Every variant carries enough context to be
//! actionable in a diagnostic bundle, and none of them embed credentials.

use std::time::Duration;

/// Result alias used across Phoenix.
pub type Result<T, E = PhoenixError> = std::result::Result<T, E>;

/// Broad failure class, used for metrics and retry decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorClass {
    Configuration,
    Validation,
    NotFound,
    Storage,
    Provider,
    RateLimited,
    Timeout,
    Cancelled,
    Permission,
    /// Two writers tried to change the same versioned record; the caller must re-read
    /// and retry. Distinct from `Permission`: the caller is allowed to do this.
    Conflict,
    ApprovalRequired,
    Tool,
    Budget,
    Io,
    Serialization,
    Unavailable,
    Internal,
}

impl ErrorClass {
    /// Stable label for metrics and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorClass::Configuration => "configuration",
            ErrorClass::Validation => "validation",
            ErrorClass::NotFound => "not_found",
            ErrorClass::Storage => "storage",
            ErrorClass::Provider => "provider",
            ErrorClass::RateLimited => "rate_limited",
            ErrorClass::Timeout => "timeout",
            ErrorClass::Cancelled => "cancelled",
            ErrorClass::Permission => "permission",
            ErrorClass::Conflict => "conflict",
            ErrorClass::ApprovalRequired => "approval_required",
            ErrorClass::Tool => "tool",
            ErrorClass::Budget => "budget",
            ErrorClass::Io => "io",
            ErrorClass::Serialization => "serialization",
            ErrorClass::Unavailable => "unavailable",
            ErrorClass::Internal => "internal",
        }
    }

    /// Whether retrying the identical operation could plausibly succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            ErrorClass::Provider
                | ErrorClass::RateLimited
                | ErrorClass::Timeout
                | ErrorClass::Unavailable
        )
    }
}

/// The canonical Phoenix error.
#[derive(Debug, thiserror::Error)]
pub enum PhoenixError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("{entity} not found: {id}")]
    NotFound { entity: &'static str, id: String },

    #[error("storage error: {0}")]
    Storage(String),

    #[error("provider `{provider}` failed: {message}")]
    Provider {
        provider: String,
        message: String,
        status: Option<u16>,
        retryable: bool,
    },

    #[error("provider `{provider}` rate limited (retry after {retry_after_ms}ms)")]
    RateLimited {
        provider: String,
        retry_after_ms: u64,
    },

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("operation cancelled")]
    Cancelled,

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// An optimistic-concurrency precondition failed (stale version). The caller is
    /// authorized, so this is a conflict rather than a permission error.
    #[error("conflict: {0}")]
    Conflict(String),

    #[error("approval required for {tool}: {reason}")]
    ApprovalRequired {
        tool: String,
        reason: String,
        approval_id: String,
    },

    #[error("model `{model}` does not support {capability}: {detail}")]
    UnsupportedCapability {
        model: String,
        capability: String,
        detail: String,
    },

    #[error("tool `{tool}` failed: {message}")]
    Tool { tool: String, message: String },

    #[error("budget exhausted: {0}")]
    BudgetExhausted(String),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("service unavailable: {0}")]
    Unavailable(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl PhoenixError {
    /// Classify the error for metrics and retry policy.
    pub fn class(&self) -> ErrorClass {
        match self {
            PhoenixError::Config(_) => ErrorClass::Configuration,
            PhoenixError::Invalid(_) => ErrorClass::Validation,
            PhoenixError::NotFound { .. } => ErrorClass::NotFound,
            PhoenixError::Storage(_) => ErrorClass::Storage,
            PhoenixError::Provider { .. } => ErrorClass::Provider,
            PhoenixError::RateLimited { .. } => ErrorClass::RateLimited,
            PhoenixError::Timeout(_) => ErrorClass::Timeout,
            PhoenixError::Cancelled => ErrorClass::Cancelled,
            PhoenixError::PermissionDenied(_) => ErrorClass::Permission,
            PhoenixError::Conflict(_) => ErrorClass::Conflict,
            PhoenixError::ApprovalRequired { .. } => ErrorClass::ApprovalRequired,
            PhoenixError::UnsupportedCapability { .. } => ErrorClass::Validation,
            PhoenixError::Tool { .. } => ErrorClass::Tool,
            PhoenixError::BudgetExhausted(_) => ErrorClass::Budget,
            PhoenixError::Io(_) => ErrorClass::Io,
            PhoenixError::Serde(_) => ErrorClass::Serialization,
            PhoenixError::Unavailable(_) => ErrorClass::Unavailable,
            PhoenixError::Internal(_) => ErrorClass::Internal,
        }
    }

    /// Whether the operation may be retried as-is.
    pub fn is_retryable(&self) -> bool {
        match self {
            PhoenixError::Provider { retryable, .. } => *retryable,
            other => other.class().is_retryable(),
        }
    }

    /// Suggested delay before a retry, when the upstream told us.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            PhoenixError::RateLimited { retry_after_ms, .. } => {
                Some(Duration::from_millis(*retry_after_ms))
            }
            _ => None,
        }
    }

    /// Whether the error is caused by the caller rather than the system.
    pub fn is_client_error(&self) -> bool {
        matches!(
            self.class(),
            ErrorClass::Configuration
                | ErrorClass::Validation
                | ErrorClass::NotFound
                | ErrorClass::Permission
                | ErrorClass::Conflict
                | ErrorClass::ApprovalRequired
                | ErrorClass::Budget
        )
    }

    /// Short, secret-free message suitable for an API response body.
    pub fn public_message(&self) -> String {
        match self {
            PhoenixError::Storage(_) | PhoenixError::Internal(_) => {
                "internal error; see server logs for the correlation id".to_string()
            }
            other => other.to_string(),
        }
    }

    /// Helper for provider failures.
    pub fn provider(provider: impl Into<String>, message: impl Into<String>) -> Self {
        PhoenixError::Provider {
            provider: provider.into(),
            message: message.into(),
            status: None,
            retryable: false,
        }
    }

    /// Helper for provider HTTP failures.
    pub fn provider_status(
        provider: impl Into<String>,
        message: impl Into<String>,
        status: u16,
    ) -> Self {
        PhoenixError::Provider {
            provider: provider.into(),
            message: message.into(),
            status: Some(status),
            retryable: status == 408 || status == 409 || status == 429 || status >= 500,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_errors_are_retryable() {
        let err = PhoenixError::provider_status("openai", "boom", 503);
        assert!(err.is_retryable());
        assert_eq!(err.class(), ErrorClass::Provider);
    }

    #[test]
    fn client_errors_are_not_retryable() {
        let err = PhoenixError::provider_status("openai", "bad request", 400);
        assert!(!err.is_retryable());
    }

    #[test]
    fn internal_errors_are_redacted_publicly() {
        let err = PhoenixError::Storage("disk /dev/sda failed".into());
        assert!(!err.public_message().contains("/dev/sda"));
    }

    #[test]
    fn rate_limit_exposes_retry_after() {
        let err = PhoenixError::RateLimited {
            provider: "x".into(),
            retry_after_ms: 1500,
        };
        assert_eq!(err.retry_after(), Some(Duration::from_millis(1500)));
    }
}
