//! Pure terminal-state data types and constructors.
//!
//! These types encode the observed dead-letter thresholds (10, 5 and 3) and the
//! SDK reversible-effect unwind. They have no dependency on a host or store.

/// How a failing job reaches a terminal state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalPolicy {
    /// Dead-letter after ten consecutive failures (canonical scheduler).
    DeadLetterAfter10,
    /// Dead-letter after five consecutive failures (legacy automation loop).
    DeadLetterAfter5,
    /// Dead-letter after three consecutive failures (control-plane loop).
    DeadLetterAfter3,
    /// Unwind reversible SDK effects before recording a clean terminal state.
    ReversibleEffectUnwind {
        /// Failure count at which the unwind runs.
        after_failures: u32,
    },
}

impl TerminalPolicy {
    /// Dead-letter threshold of the canonical scheduler.
    pub const CANONICAL_FAILURE_LIMIT: u32 = 10;
    /// Dead-letter threshold of the legacy automation loop.
    pub const LEGACY_FAILURE_LIMIT: u32 = 5;
    /// Dead-letter threshold of the control-plane loop.
    pub const CONTROL_PLANE_FAILURE_LIMIT: u32 = 3;

    /// Constructs the ten-failure dead-letter policy.
    pub const fn dead_letter_after_10() -> Self {
        Self::DeadLetterAfter10
    }

    /// Constructs the five-failure dead-letter policy.
    pub const fn dead_letter_after_5() -> Self {
        Self::DeadLetterAfter5
    }

    /// Constructs the three-failure dead-letter policy.
    pub const fn dead_letter_after_3() -> Self {
        Self::DeadLetterAfter3
    }

    /// Constructs the reversible-effect unwind policy.
    pub const fn reversible_effect_unwind(after_failures: u32) -> Self {
        Self::ReversibleEffectUnwind { after_failures }
    }

    /// Failure count at which this policy terminates the job.
    pub const fn failure_limit(&self) -> u32 {
        match *self {
            Self::DeadLetterAfter10 => Self::CANONICAL_FAILURE_LIMIT,
            Self::DeadLetterAfter5 => Self::LEGACY_FAILURE_LIMIT,
            Self::DeadLetterAfter3 => Self::CONTROL_PLANE_FAILURE_LIMIT,
            Self::ReversibleEffectUnwind { after_failures } => after_failures,
        }
    }

    /// Whether reversible SDK effects must be unwound before terminal state.
    pub const fn unwind_reversible_effects(&self) -> bool {
        matches!(*self, Self::ReversibleEffectUnwind { .. })
    }
}

impl Default for TerminalPolicy {
    fn default() -> Self {
        Self::DeadLetterAfter10
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equiv_terminal_thresholds_10_5_3() {
        assert_eq!(TerminalPolicy::CANONICAL_FAILURE_LIMIT, 10);
        assert_eq!(TerminalPolicy::LEGACY_FAILURE_LIMIT, 5);
        assert_eq!(TerminalPolicy::CONTROL_PLANE_FAILURE_LIMIT, 3);
        assert_eq!(TerminalPolicy::dead_letter_after_10().failure_limit(), 10);
        assert_eq!(TerminalPolicy::dead_letter_after_5().failure_limit(), 5);
        assert_eq!(TerminalPolicy::dead_letter_after_3().failure_limit(), 3);
        assert_eq!(TerminalPolicy::default().failure_limit(), 10);
    }

    #[test]
    fn equiv_terminal_e4_unwind_clean() {
        let policy = TerminalPolicy::reversible_effect_unwind(7);
        assert_eq!(policy.failure_limit(), 7);
        assert!(policy.unwind_reversible_effects());
        assert!(!TerminalPolicy::DeadLetterAfter10.unwind_reversible_effects());
        assert!(!TerminalPolicy::DeadLetterAfter5.unwind_reversible_effects());
        assert!(!TerminalPolicy::DeadLetterAfter3.unwind_reversible_effects());
    }
}
