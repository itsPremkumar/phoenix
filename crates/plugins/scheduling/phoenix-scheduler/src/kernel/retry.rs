//! Pure retry/backoff data types and constructors.
//!
//! The arithmetic here is self-contained: no storage, host, or plugin types are
//! referenced. Each variant preserves one of the six backoff curves observed in
//! the pre-consolidation scheduler loops.

/// One of the six backoff curves observed in the pre-consolidation loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackoffPolicy {
    /// Automation failure backoff: `30 * 2^n` seconds, capped at 3600 seconds.
    AutomationFailure,
    /// Reconnect backoff: `2000 << n` milliseconds, capped at 60000 ms.
    Reconnect,
    /// Poll backoff: `50 << n` milliseconds, capped at the poll interval.
    Poll,
    /// Dispatch backoff: `250 << n` milliseconds, capped at 8000 ms.
    Dispatch,
    /// Linear backoff: `250 * n` milliseconds, capped at 30000 ms.
    Linear,
    /// Notification backoff: `poll * 2^n` milliseconds.
    Notification,
}

impl BackoffPolicy {
    /// Base of the automation failure curve, in seconds.
    pub const AUTOMATION_FAILURE_BASE_SECONDS: i64 = 30;
    /// Cap of the automation failure curve, in seconds.
    pub const AUTOMATION_FAILURE_CAP_SECONDS: i64 = 3600;
    /// Base of the reconnect curve, in milliseconds.
    pub const RECONNECT_BASE_MS: u64 = 2_000;
    /// Cap of the reconnect curve, in milliseconds.
    pub const RECONNECT_CAP_MS: u64 = 60_000;
    /// Base of the poll curve, in milliseconds.
    pub const POLL_BASE_MS: u64 = 50;
    /// Base of the dispatch curve, in milliseconds.
    pub const DISPATCH_BASE_MS: u64 = 250;
    /// Cap of the dispatch curve, in milliseconds.
    pub const DISPATCH_CAP_MS: u64 = 8_000;
    /// Step of the linear curve, in milliseconds.
    pub const LINEAR_STEP_MS: u64 = 250;
    /// Cap of the linear curve, in milliseconds.
    pub const LINEAR_CAP_MS: u64 = 30_000;

    /// Constructs the automation failure curve (`30 * 2^n`, cap 3600s).
    pub const fn automation_failure() -> Self {
        Self::AutomationFailure
    }

    /// Constructs the reconnect curve (`2000 << n`, cap 60000ms).
    pub const fn reconnect() -> Self {
        Self::Reconnect
    }

    /// Constructs the poll curve (`50 << n`, capped by the poll interval).
    pub const fn poll() -> Self {
        Self::Poll
    }

    /// Constructs the dispatch curve (`250 << n`, cap 8000ms).
    pub const fn dispatch() -> Self {
        Self::Dispatch
    }

    /// Constructs the linear curve (`250 * n`, cap 30000ms).
    pub const fn linear() -> Self {
        Self::Linear
    }

    /// Constructs the notification curve (`poll * 2^n`).
    pub const fn notification() -> Self {
        Self::Notification
    }

    /// The curve used by the canonical scheduler today.
    pub const fn canonical() -> Self {
        Self::AutomationFailure
    }

    /// Returns the delay in milliseconds for a 1-based attempt count.
    ///
    /// `poll_ms` is only consulted by the poll and notification curves; a zero
    /// value is treated as one millisecond. Exponents are saturated so very
    /// large attempt counts cannot overflow.
    pub fn delay_ms(&self, attempt: u32, poll_ms: u64) -> u64 {
        let n = attempt.min(20);
        let shifted = |base: u64, cap: u64| -> u64 {
            let multiplier = 1u64.checked_shl(n).unwrap_or(u64::MAX);
            base.saturating_mul(multiplier).min(cap).max(base)
        };
        match *self {
            Self::AutomationFailure => {
                let exponent = attempt.min(10);
                let seconds = Self::AUTOMATION_FAILURE_BASE_SECONDS
                    .saturating_mul(2i64.saturating_pow(exponent))
                    .min(Self::AUTOMATION_FAILURE_CAP_SECONDS);
                (seconds as u64).saturating_mul(1_000)
            }
            Self::Reconnect => shifted(Self::RECONNECT_BASE_MS, Self::RECONNECT_CAP_MS),
            Self::Poll => shifted(Self::POLL_BASE_MS, poll_ms.max(Self::POLL_BASE_MS)),
            Self::Dispatch => shifted(Self::DISPATCH_BASE_MS, Self::DISPATCH_CAP_MS),
            Self::Linear => u64::from(attempt)
                .saturating_mul(Self::LINEAR_STEP_MS)
                .min(Self::LINEAR_CAP_MS)
                .max(Self::LINEAR_STEP_MS),
            Self::Notification => {
                let multiplier = 1u64.checked_shl(n).unwrap_or(u64::MAX);
                poll_ms.max(1).saturating_mul(multiplier)
            }
        }
    }
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self::canonical()
    }
}
