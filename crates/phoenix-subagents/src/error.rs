//! The subagent platform's error vocabulary.
//!
//! Every failure a subagent can produce is one of these variants, so callers can
//! branch on the *kind* of failure without parsing strings, and the runtime can
//! decide what each kind means for the run's terminal state.

use thiserror::Error;

/// Everything that can go wrong in the subagent lifecycle.
#[derive(Debug, Clone, Error)]
pub enum SubagentError {
    /// The spawn request itself is malformed: a blank goal, an unknown field, a
    /// budget that widens the parent's. Nothing was started.
    #[error("invalid spawn request: {0}")]
    InvalidRequest(String),

    /// A named preset, role, strategy or other contribution was not registered.
    /// Fail closed, like every Phoenix registry: the caller names the fix.
    #[error("{kind} '{name}' is not registered: {reason}")]
    NotRegistered {
        kind: &'static str,
        name: String,
        reason: String,
    },

    /// The requested work is outside the budget the parent granted: too many
    /// concurrent children, too deep a lineage, too many steps. Nothing ran.
    #[error("budget refused: {0}")]
    BudgetExceeded(String),

    /// The state machine refused a transition. This is a programming error in
    /// Phoenix terms, but it is reported, never silently absorbed.
    #[error("illegal transition {from} -> {to}: {reason}")]
    IllegalTransition {
        from: String,
        to: String,
        reason: String,
    },

    /// The run was cancelled before it finished. The cancel flag is the source of
    /// truth; this error is only its terminal form.
    #[error("run {0} was cancelled")]
    Cancelled(String),

    /// The child executed and failed. The message is what the executor reported.
    #[error("run {run_id} failed: {message}")]
    ExecutionFailed { run_id: String, message: String },

    /// Verification refused to promote the result to `completed`.
    #[error("verification refused run {0}: {1}")]
    VerificationRefused(String, String),

    /// The run store refused a write, or the durable state disagrees with the
    /// runtime's. Durable facts stay authoritative.
    #[error("run store failure: {0}")]
    Store(String),

    /// The run is not in a state that supports the requested operation — for
    /// example collecting a run that has not started, or resuming a closed run.
    #[error("run {0}: {1}")]
    InvalidState(String, String),

    /// The runtime is closing (or closed) and refuses new work.
    #[error("the subagent runtime is closing: {0}")]
    Closing(String),

    /// Anything an external contribution raised that does not fit the other arms.
    #[error("{0}")]
    Other(String),
}

/// The convenience alias every fallible subagent call returns.
pub type SubagentResult<T> = Result<T, SubagentError>;

impl SubagentError {
    /// Whether the error means the child never started, so a batch sibling is
    /// unaffected and a retry is meaningful.
    pub fn refused_before_start(&self) -> bool {
        matches!(
            self,
            SubagentError::InvalidRequest(_)
                | SubagentError::NotRegistered { .. }
                | SubagentError::BudgetExceeded(_)
        )
    }

    /// The coarse failure class recorded on the durable run row, mirroring
    /// `RunRepository::classify_run_failure`'s bounded vocabulary.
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
