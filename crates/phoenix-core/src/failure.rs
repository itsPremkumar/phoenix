//! The failure taxonomy for a node's work.
//!
//! A run that stops says "something went wrong" and leaves a free-form message. That is
//! not enough to act on: the operator has to read the message to learn whether to retry,
//! to fix a credential, or to ask a human.
//!
//! The taxonomy answers that question with a *class* and a *rule*. There are nineteen
//! classes, each with the rule that produced it, and the rule is disclosed so a reader can
//! check the classification instead of trusting it. A failure that matches no rule is
//! `unknown` — never a class that suggests the work was fine.

use crate::error::PhoenixError;

/// Why a node's work stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeFailureClass {
    /// The credential was missing, expired or rejected.
    Auth,
    /// The provider asked the caller to slow down.
    RateLimit,
    /// A security control refused the action.
    SecurityBlock,
    /// The process sandbox refused the action.
    SandboxDenied,
    /// The worker that owned the work died; the run was recovered.
    WorkerLost,
    /// A declared budget stopped the work.
    BudgetExhausted,
    /// The context window could not hold the work.
    ContextExhausted,
    /// The work needs an operator decision that never came.
    ApprovalRequired,
    /// The tool policy refused the call.
    ToolDenied,
    /// The tool ran and failed.
    ToolFailed,
    /// The provider answered with an error.
    ProviderError,
    /// The provider could not be reached.
    ProviderUnavailable,
    /// The operation ran out of time.
    Timeout,
    /// The work was cancelled.
    Cancelled,
    /// The request was malformed or invalid.
    InvalidInput,
    /// The referenced entity does not exist.
    NotFound,
    /// The database failed.
    StorageError,
    /// The configuration is wrong.
    ConfigurationError,
    /// No rule matched; the cause is not known.
    Unknown,
}

impl NodeFailureClass {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            NodeFailureClass::Auth => "auth",
            NodeFailureClass::RateLimit => "rate_limit",
            NodeFailureClass::SecurityBlock => "security_block",
            NodeFailureClass::SandboxDenied => "sandbox_denied",
            NodeFailureClass::WorkerLost => "worker_lost",
            NodeFailureClass::BudgetExhausted => "budget_exhausted",
            NodeFailureClass::ContextExhausted => "context_exhausted",
            NodeFailureClass::ApprovalRequired => "approval_required",
            NodeFailureClass::ToolDenied => "tool_denied",
            NodeFailureClass::ToolFailed => "tool_failed",
            NodeFailureClass::ProviderError => "provider_error",
            NodeFailureClass::ProviderUnavailable => "provider_unavailable",
            NodeFailureClass::Timeout => "timeout",
            NodeFailureClass::Cancelled => "cancelled",
            NodeFailureClass::InvalidInput => "invalid_input",
            NodeFailureClass::NotFound => "not_found",
            NodeFailureClass::StorageError => "storage_error",
            NodeFailureClass::ConfigurationError => "configuration_error",
            NodeFailureClass::Unknown => "unknown",
        }
    }

    /// The rule that produced the class.
    ///
    /// The rule is disclosed so that a reader can check the classification: it names the
    /// condition that matched, not a suggestion of what to do about it.
    pub fn rule(self) -> &'static str {
        match self {
            NodeFailureClass::Auth => {
                "the provider rejected the credential, or the credential was missing or expired"
            }
            NodeFailureClass::RateLimit => {
                "the provider answered with a rate-limit status or a retry-after hint"
            }
            NodeFailureClass::SecurityBlock => {
                "a security control refused the action before it ran"
            }
            NodeFailureClass::SandboxDenied => {
                "the process sandbox refused the action because it was outside the containment policy"
            }
            NodeFailureClass::WorkerLost => {
                "the process stopped while the work was in flight, so the run was recovered"
            }
            NodeFailureClass::BudgetExhausted => {
                "a declared budget (tokens, cost, steps, tool calls or wall clock) was exhausted"
            }
            NodeFailureClass::ContextExhausted => {
                "the request could not be built because the context window was full"
            }
            NodeFailureClass::ApprovalRequired => {
                "the work was parked for an operator decision that never came"
            }
            NodeFailureClass::ToolDenied => {
                "the tool policy refused the call before the tool ran"
            }
            NodeFailureClass::ToolFailed => {
                "the tool ran and reported an error"
            }
            NodeFailureClass::ProviderError => {
                "the provider answered with an error other than a rate limit"
            }
            NodeFailureClass::ProviderUnavailable => {
                "the provider could not be reached at all"
            }
            NodeFailureClass::Timeout => "the operation ran out of time",
            NodeFailureClass::Cancelled => "the work was cancelled",
            NodeFailureClass::InvalidInput => {
                "the request was malformed or failed validation before any work started"
            }
            NodeFailureClass::NotFound => "the referenced entity does not exist",
            NodeFailureClass::StorageError => "the database failed",
            NodeFailureClass::ConfigurationError => "the configuration is wrong or incomplete",
            NodeFailureClass::Unknown => {
                "no rule matched; the cause is not known and is not guessed"
            }
        }
    }

    /// Whether the same work may be tried again unchanged.
    pub fn is_retryable(self) -> bool {
        matches!(
            self,
            NodeFailureClass::RateLimit
                | NodeFailureClass::ProviderUnavailable
                | NodeFailureClass::Timeout
                | NodeFailureClass::WorkerLost
        )
    }

    /// Whether a human has to look at it.
    pub fn needs_human(self) -> bool {
        matches!(
            self,
            NodeFailureClass::Auth
                | NodeFailureClass::SecurityBlock
                | NodeFailureClass::SandboxDenied
                | NodeFailureClass::ApprovalRequired
                | NodeFailureClass::ConfigurationError
                | NodeFailureClass::Unknown
        )
    }

    /// Every class, in a stable order.
    pub fn all() -> [NodeFailureClass; 19] {
        [
            NodeFailureClass::Auth,
            NodeFailureClass::RateLimit,
            NodeFailureClass::SecurityBlock,
            NodeFailureClass::SandboxDenied,
            NodeFailureClass::WorkerLost,
            NodeFailureClass::BudgetExhausted,
            NodeFailureClass::ContextExhausted,
            NodeFailureClass::ApprovalRequired,
            NodeFailureClass::ToolDenied,
            NodeFailureClass::ToolFailed,
            NodeFailureClass::ProviderError,
            NodeFailureClass::ProviderUnavailable,
            NodeFailureClass::Timeout,
            NodeFailureClass::Cancelled,
            NodeFailureClass::InvalidInput,
            NodeFailureClass::NotFound,
            NodeFailureClass::StorageError,
            NodeFailureClass::ConfigurationError,
            NodeFailureClass::Unknown,
        ]
    }

    /// Parse a stored class name.
    pub fn parse(raw: &str) -> Option<NodeFailureClass> {
        NodeFailureClass::all()
            .into_iter()
            .find(|class| class.as_str() == raw.trim())
    }
}

/// Classify an error.
///
/// The classification is deterministic: the same error always yields the same class, and
/// the rule that matched is published with the class.
pub fn classify(error: &PhoenixError) -> NodeFailureClass {
    match error {
        PhoenixError::Config(_) => NodeFailureClass::ConfigurationError,
        PhoenixError::Invalid(_) => NodeFailureClass::InvalidInput,
        PhoenixError::NotFound { .. } => NodeFailureClass::NotFound,
        PhoenixError::Storage(_) => NodeFailureClass::StorageError,
        PhoenixError::Provider {
            status, retryable, ..
        } => {
            if *retryable {
                NodeFailureClass::ProviderUnavailable
            } else if matches!(status, Some(401) | Some(403)) {
                NodeFailureClass::Auth
            } else if matches!(status, Some(429)) {
                NodeFailureClass::RateLimit
            } else {
                NodeFailureClass::ProviderError
            }
        }
        PhoenixError::RateLimited { .. } => NodeFailureClass::RateLimit,
        PhoenixError::Timeout(_) => NodeFailureClass::Timeout,
        PhoenixError::Cancelled => NodeFailureClass::Cancelled,
        PhoenixError::PermissionDenied(message) => {
            if message.contains("sandbox") {
                NodeFailureClass::SandboxDenied
            } else {
                NodeFailureClass::ToolDenied
            }
        }
        // A stale optimistic-concurrency version is a bad precondition in the request,
        // not a refused permission and not a lost worker: the caller is allowed to act,
        // it just acted on an outdated read. Classified as invalid input so run
        // diagnostics do not suggest a security or infrastructure fault.
        PhoenixError::Conflict(_) => NodeFailureClass::InvalidInput,
        PhoenixError::ApprovalRequired { .. } => NodeFailureClass::ApprovalRequired,
        PhoenixError::UnsupportedCapability { .. } => NodeFailureClass::InvalidInput,
        PhoenixError::Tool { .. } => NodeFailureClass::ToolFailed,
        PhoenixError::BudgetExhausted(_) => NodeFailureClass::BudgetExhausted,
        PhoenixError::Io(_) => NodeFailureClass::StorageError,
        PhoenixError::Serde(_) => NodeFailureClass::InvalidInput,
        PhoenixError::Unavailable(_) => NodeFailureClass::ProviderUnavailable,
        PhoenixError::Internal(message) => {
            if message.contains("context") {
                NodeFailureClass::ContextExhausted
            } else if message.contains("recovered") || message.contains("interrupted") {
                NodeFailureClass::WorkerLost
            } else {
                NodeFailureClass::Unknown
            }
        } // Every variant is classified. A new error variant is a compile error here, so
          // the taxonomy cannot fall behind the error space without anyone noticing.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_nineteen_classes_and_each_one_publishes_its_rule() {
        let all = NodeFailureClass::all();
        assert_eq!(all.len(), 19);
        for class in all {
            assert!(!class.rule().is_empty(), "{} has no rule", class.as_str());
        }
    }

    #[test]
    fn the_classification_is_deterministic() {
        let error = PhoenixError::RateLimited {
            provider: "test".into(),
            retry_after_ms: 10,
        };
        assert_eq!(classify(&error), NodeFailureClass::RateLimit);
        assert_eq!(classify(&error), NodeFailureClass::RateLimit);
    }

    #[test]
    fn a_provider_rejection_is_an_auth_failure() {
        let error = PhoenixError::Provider {
            provider: "test".into(),
            message: "invalid api key".into(),
            status: Some(401),
            retryable: false,
        };
        assert_eq!(classify(&error), NodeFailureClass::Auth);
        assert!(NodeFailureClass::Auth.needs_human());
    }

    #[test]
    fn an_unmatched_failure_is_unknown_rather_than_assumed_to_be_fine() {
        let error = PhoenixError::Internal("something odd".into());
        assert_eq!(classify(&error), NodeFailureClass::Unknown);
        assert!(NodeFailureClass::Unknown.needs_human());
    }

    #[test]
    fn a_rate_limit_may_be_tried_again_unchanged() {
        assert!(NodeFailureClass::RateLimit.is_retryable());
        assert!(!NodeFailureClass::ToolFailed.is_retryable());
    }
}
