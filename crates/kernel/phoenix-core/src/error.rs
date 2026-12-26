use std::time::Duration;

pub type Result<T, E = PhoenixError> = std::result::Result<T, E>;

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
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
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

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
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
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            PhoenixError::Config(_) => ErrorClass::Configuration,
            PhoenixError::Invalid(_) | PhoenixError::UnsupportedCapability { .. } => {
                ErrorClass::Validation
            }
            PhoenixError::NotFound { .. } => ErrorClass::NotFound,
            PhoenixError::Storage(_) => ErrorClass::Storage,
            PhoenixError::Provider { .. } => ErrorClass::Provider,
            PhoenixError::RateLimited { .. } => ErrorClass::RateLimited,
            PhoenixError::Timeout(_) => ErrorClass::Timeout,
            PhoenixError::Cancelled => ErrorClass::Cancelled,
            PhoenixError::PermissionDenied(_) => ErrorClass::Permission,
            PhoenixError::Conflict(_) => ErrorClass::Conflict,
            PhoenixError::ApprovalRequired { .. } => ErrorClass::ApprovalRequired,
            PhoenixError::Tool { .. } => ErrorClass::Tool,
            PhoenixError::BudgetExhausted(_) => ErrorClass::Budget,
            PhoenixError::Io(_) => ErrorClass::Io,
            PhoenixError::Serde(_) => ErrorClass::Serialization,
            PhoenixError::Unavailable(_) => ErrorClass::Unavailable,
            PhoenixError::Internal(_) => ErrorClass::Internal,
        }
    }

    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            PhoenixError::Provider { retryable, .. } => *retryable,
            other => other.class().is_retryable(),
        }
    }

    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            PhoenixError::RateLimited { retry_after_ms, .. } => {
                Some(Duration::from_millis(*retry_after_ms))
            }
            _ => None,
        }
    }

    #[must_use]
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

    #[must_use]
    pub fn public_message(&self) -> String {
        match self {
            PhoenixError::Storage(_) | PhoenixError::Internal(_) => {
                "internal error; see server logs for the correlation id".to_string()
            }
            other => other.to_string(),
        }
    }

    /// Like [`Self::public_message`], but names the request's correlation id
    /// for redacted server errors so a caller can quote it when asking for
    /// the matching log/span records. A blank id falls back to
    /// [`Self::public_message`].
    #[must_use]
    pub fn public_message_with_correlation_id(&self, correlation_id: &str) -> String {
        let correlation_id = correlation_id.trim();
        match self {
            PhoenixError::Storage(_) | PhoenixError::Internal(_) if !correlation_id.is_empty() => {
                format!("internal error; see server logs for the correlation id {correlation_id}")
            }
            other => other.public_message(),
        }
    }

    pub fn provider(provider: impl Into<String>, message: impl Into<String>) -> Self {
        PhoenixError::Provider {
            provider: provider.into(),
            message: message.into(),
            status: None,
            retryable: false,
        }
    }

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
    fn internal_errors_name_the_correlation_id_when_supplied() {
        let err = PhoenixError::Storage("disk /dev/sda failed".into());
        let message = err.public_message_with_correlation_id("req_123");
        assert!(message.contains("req_123"), "{message}");
        assert!(!message.contains("/dev/sda"), "{message}");
        assert_eq!(
            err.public_message_with_correlation_id("  "),
            err.public_message()
        );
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
