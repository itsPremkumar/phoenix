use thiserror::Error;

#[derive(Debug, Clone, Error)]
pub enum SubagentError {
    #[error("invalid spawn request: {0}")]
    InvalidRequest(String),

    #[error("{kind} '{name}' is not registered: {reason}")]
    NotRegistered {
        kind: &'static str,
        name: String,
        reason: String,
    },

    #[error("budget refused: {0}")]
    BudgetExceeded(String),

    #[error("illegal transition {from} -> {to}: {reason}")]
    IllegalTransition {
        from: String,
        to: String,
        reason: String,
    },

    #[error("run {0} was cancelled")]
    Cancelled(String),

    #[error("run {run_id} failed: {message}")]
    ExecutionFailed { run_id: String, message: String },

    #[error("verification refused run {0}: {1}")]
    VerificationRefused(String, String),

    #[error("run store failure: {0}")]
    Store(String),

    #[error("run {0}: {1}")]
    InvalidState(String, String),

    #[error("the subagent runtime is closing: {0}")]
    Closing(String),

    #[error("{0}")]
    Other(String),
}

pub type SubagentResult<T> = Result<T, SubagentError>;

impl SubagentError {
    pub fn refused_before_start(&self) -> bool {
        matches!(
            self,
            SubagentError::InvalidRequest(_)
                | SubagentError::NotRegistered { .. }
                | SubagentError::BudgetExceeded(_)
        )
    }

    pub fn failure_class(&self) -> &'static str {
        match self {
            SubagentError::Cancelled(_) => "cancelled",
            SubagentError::VerificationRefused(_, _) => "verification",
            SubagentError::BudgetExceeded(_) => "budget",
            SubagentError::ExecutionFailed { .. } => "execution",
            _ => "internal",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_classes_are_bounded_and_stable() {
        assert_eq!(
            SubagentError::Cancelled("r1".into()).failure_class(),
            "cancelled"
        );
        assert_eq!(
            SubagentError::VerificationRefused("r1".into(), "no evidence".into()).failure_class(),
            "verification"
        );
        assert_eq!(
            SubagentError::BudgetExceeded("too deep".into()).failure_class(),
            "budget"
        );
        assert_eq!(
            SubagentError::ExecutionFailed {
                run_id: "r1".into(),
                message: "boom".into()
            }
            .failure_class(),
            "execution"
        );
        assert_eq!(SubagentError::Store("x".into()).failure_class(), "internal");
    }

    #[test]
    fn only_pre_start_refusals_allow_retrying_siblings() {
        assert!(SubagentError::NotRegistered {
            kind: "preset",
            name: "x".into(),
            reason: "missing".into()
        }
        .refused_before_start());
        assert!(!SubagentError::ExecutionFailed {
            run_id: "r".into(),
            message: "late".into()
        }
        .refused_before_start());
    }
}
