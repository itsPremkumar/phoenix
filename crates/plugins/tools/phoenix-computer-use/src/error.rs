//! Typed errors for the computer-use plugin.

use std::fmt;

/// The error codes the `computer-use` binary reports in its JSON responses.
///
/// The known variants are the driver's documented codes; a code this build
/// does not know is preserved as [`ToolErrorCode::Unknown`] instead of being
/// flattened into a generic error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolErrorCode {
    InvalidArguments,
    IoError,
    Unsupported,
    AppNotFound,
    WindowNotFound,
    ElementNotFound,
    StaleElement,
    PermissionRequired,
    PolicyDenied,
    ConfirmRequired,
    ConfirmDenied,
    BlockedUrl,
    Paused,
    CdpUnavailable,
    DisplayUnavailable,
    Unknown(String),
}

impl ToolErrorCode {
    /// Parse the driver's wire code. Unknown codes are preserved.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "invalid_arguments" => Self::InvalidArguments,
            "io_error" => Self::IoError,
            "unsupported" => Self::Unsupported,
            "app_not_found" => Self::AppNotFound,
            "window_not_found" => Self::WindowNotFound,
            "element_not_found" => Self::ElementNotFound,
            "stale_element" => Self::StaleElement,
            "permission_required" => Self::PermissionRequired,
            "policy_denied" => Self::PolicyDenied,
            "confirm_required" => Self::ConfirmRequired,
            "confirm_denied" => Self::ConfirmDenied,
            "blocked_url" => Self::BlockedUrl,
            "paused" => Self::Paused,
            "cdp_unavailable" => Self::CdpUnavailable,
            "display_unavailable" => Self::DisplayUnavailable,
            other => Self::Unknown(other.to_owned()),
        }
    }

    /// The driver's wire code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::InvalidArguments => "invalid_arguments",
            Self::IoError => "io_error",
            Self::Unsupported => "unsupported",
            Self::AppNotFound => "app_not_found",
            Self::WindowNotFound => "window_not_found",
            Self::ElementNotFound => "element_not_found",
            Self::StaleElement => "stale_element",
            Self::PermissionRequired => "permission_required",
            Self::PolicyDenied => "policy_denied",
            Self::ConfirmRequired => "confirm_required",
            Self::ConfirmDenied => "confirm_denied",
            Self::BlockedUrl => "blocked_url",
            Self::Paused => "paused",
            Self::CdpUnavailable => "cdp_unavailable",
            Self::DisplayUnavailable => "display_unavailable",
            Self::Unknown(code) => code,
        }
    }
}

impl fmt::Display for ToolErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Everything the computer-use surface can fail with.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ComputerError {
    #[error("computer-use is not installed: `{binary}` was not found")]
    NotInstalled { binary: String },
    #[error("computer-use is not configured: set a binary path in the computer-use settings")]
    NotConfigured,
    #[error("the computer-use process could not be started: {reason}")]
    Spawn { reason: String },
    #[error("the computer-use process did not answer within {deadline_ms} ms")]
    Timeout { deadline_ms: u64 },
    #[error("the computer-use session is closed")]
    SessionClosed,
    #[error("the computer-use process exited unexpectedly: {status}")]
    ProcessExited { status: String },
    #[error("the computer-use response exceeds the {limit_bytes}-byte bound")]
    ResponseTooLarge { limit_bytes: usize },
    #[error("the computer-use protocol response was invalid: {reason}")]
    Protocol { reason: String },
    #[error("computer-use reported `{code}`: {message}")]
    Tool {
        code: ToolErrorCode,
        message: String,
    },
    #[error("policy refused the request ({rule}): {reason}")]
    PolicyDenied { rule: &'static str, reason: String },
    #[error("policy refused to read or write the password field at element {element}")]
    PasswordField { element: u64 },
    #[error("the action rate limit of {limit} actions per second was exceeded")]
    RateLimited { limit: u32 },
    #[error("invalid arguments: {reason}")]
    InvalidArguments { reason: String },
}

impl ComputerError {
    /// A stable machine-readable code for routers and tool output.
    #[must_use]
    pub fn code(&self) -> &str {
        match self {
            Self::NotInstalled { .. } => "not_installed",
            Self::NotConfigured => "not_configured",
            Self::Spawn { .. } => "spawn_failed",
            Self::Timeout { .. } => "timeout",
            Self::SessionClosed => "session_closed",
            Self::ProcessExited { .. } => "process_exited",
            Self::ResponseTooLarge { .. } => "response_too_large",
            Self::Protocol { .. } => "protocol_error",
            Self::Tool { code, .. } => code.as_str(),
            Self::PolicyDenied { .. } => "policy_denied",
            Self::PasswordField { .. } => "password_field",
            Self::RateLimited { .. } => "rate_limited",
            Self::InvalidArguments { .. } => "invalid_arguments",
        }
    }

    /// The policy rule that refused the request, when a policy refused it.
    #[must_use]
    pub fn policy_rule(&self) -> Option<&'static str> {
        match self {
            Self::PolicyDenied { rule, .. } => Some(rule),
            Self::PasswordField { .. } => Some(crate::policy::RULE_PASSWORD_FIELD),
            Self::RateLimited { .. } => Some(crate::policy::RULE_RATE_LIMIT),
            _ => None,
        }
    }

    /// Whether the failure leaves the driver session unusable.
    #[must_use]
    pub fn closes_session(&self) -> bool {
        matches!(
            self,
            Self::Timeout { .. }
                | Self::SessionClosed
                | Self::ProcessExited { .. }
                | Self::ResponseTooLarge { .. }
                | Self::Protocol { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_wire_code_round_trips() {
        for code in [
            "invalid_arguments",
            "io_error",
            "unsupported",
            "app_not_found",
            "window_not_found",
            "element_not_found",
            "stale_element",
            "permission_required",
            "policy_denied",
            "confirm_required",
            "confirm_denied",
            "blocked_url",
            "paused",
            "cdp_unavailable",
            "display_unavailable",
        ] {
            let parsed = ToolErrorCode::parse(code);
            assert_eq!(parsed.as_str(), code);
            assert!(!matches!(parsed, ToolErrorCode::Unknown(_)));
        }
    }

    #[test]
    fn an_unknown_wire_code_is_preserved() {
        let parsed = ToolErrorCode::parse("future_code");
        assert_eq!(parsed, ToolErrorCode::Unknown("future_code".into()));
        assert_eq!(parsed.as_str(), "future_code");
    }

    #[test]
    fn policy_refusals_expose_their_rule() {
        let denied = ComputerError::PolicyDenied {
            rule: crate::policy::RULE_APP_ALLOWLIST,
            reason: "not allowlisted".into(),
        };
        assert_eq!(denied.code(), "policy_denied");
        assert_eq!(
            denied.policy_rule(),
            Some(crate::policy::RULE_APP_ALLOWLIST)
        );

        let password = ComputerError::PasswordField { element: 3 };
        assert_eq!(
            password.policy_rule(),
            Some(crate::policy::RULE_PASSWORD_FIELD)
        );
        assert_eq!(password.code(), "password_field");

        let rate = ComputerError::RateLimited { limit: 10 };
        assert_eq!(rate.policy_rule(), Some(crate::policy::RULE_RATE_LIMIT));
    }

    #[test]
    fn only_transport_failures_close_the_session() {
        assert!(ComputerError::Timeout { deadline_ms: 5 }.closes_session());
        assert!(ComputerError::SessionClosed.closes_session());
        assert!(!ComputerError::RateLimited { limit: 1 }.closes_session());
        assert!(!ComputerError::InvalidArguments { reason: "x".into() }.closes_session());
    }
}
