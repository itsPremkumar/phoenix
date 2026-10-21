//! The provider wire and fallback harness.
//!
//! A provider can fail in several ways, and the response to each is different: a rate limit
//! is worth retrying, a bad request is not, and a provider that is down should be replaced by
//! the fallback rather than retried into the same wall.
//!
//! This harness checks that the router's decisions match those shapes. It is offline: it
//! exercises the decision function against a table of failures, so the behaviour is pinned
//! without needing a provider that actually fails.

use serde::{Deserialize, Serialize};

/// How a provider failure should be handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackDecision {
    /// Try the same provider again.
    RetrySame,
    /// Move to the next provider.
    Fallback,
    /// Give up: the request itself is wrong.
    Fail,
}

/// The kinds of failure the router distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// The provider said it was too busy.
    RateLimited,
    /// The provider is unreachable or returned a server error.
    Unavailable,
    /// The request was malformed.
    BadRequest,
    /// The provider answered but the stream broke.
    StreamInterrupted,
    /// The provider took too long.
    Timeout,
    /// The provider refused the credentials.
    Unauthorized,
}

/// The policy that maps a failure to a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackPolicy {
    /// How many times the same provider is retried.
    pub max_retries: u32,
}

impl Default for FallbackPolicy {
    fn default() -> Self {
        Self { max_retries: 2 }
    }
}

impl FallbackPolicy {
    /// What to do about a failure, given how many attempts have already been made.
    pub fn decide(&self, kind: FailureKind, attempts: u32) -> FallbackDecision {
        match kind {
            // A malformed request will be malformed next time too.
            FailureKind::BadRequest => FallbackDecision::Fail,
            // Refused credentials will still be refused.
            FailureKind::Unauthorized => FallbackDecision::Fail,
            // A timeout is worth one more try, then the fallback.
            FailureKind::Timeout => {
                if attempts < self.max_retries {
                    FallbackDecision::RetrySame
                } else {
                    FallbackDecision::Fallback
                }
            }
            // A busy provider is worth retrying, but not forever.
            FailureKind::RateLimited => {
                if attempts < self.max_retries {
                    FallbackDecision::RetrySame
                } else {
                    FallbackDecision::Fallback
                }
            }
            // A provider that is down, or a stream that broke, is the fallback's problem.
            FailureKind::Unavailable | FailureKind::StreamInterrupted => FallbackDecision::Fallback,
        }
    }
}

/// The harness's report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderWireReport {
    /// The decisions the harness made, as `(kind, attempts, decision)`.
    pub decisions: Vec<(FailureKind, u32, FallbackDecision)>,
    /// The problems the harness found.
    pub problems: Vec<String>,
}

impl ProviderWireReport {
    /// Whether every decision matched the expected one.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The decisions the policy must make.
///
/// This is the table the reference encodes: a bad request and refused credentials are
/// terminal, a busy provider is retried and then handed to the fallback, and a provider that
/// is down goes straight to the fallback.
pub fn expected_decisions() -> Vec<(FailureKind, u32, FallbackDecision)> {
    vec![
        (FailureKind::BadRequest, 0, FallbackDecision::Fail),
        (FailureKind::Unauthorized, 0, FallbackDecision::Fail),
        (FailureKind::RateLimited, 0, FallbackDecision::RetrySame),
        (FailureKind::RateLimited, 2, FallbackDecision::Fallback),
        (FailureKind::Timeout, 0, FallbackDecision::RetrySame),
        (FailureKind::Timeout, 2, FallbackDecision::Fallback),
        (FailureKind::Unavailable, 0, FallbackDecision::Fallback),
        (
            FailureKind::StreamInterrupted,
            0,
            FallbackDecision::Fallback,
        ),
    ]
}

/// Run the harness.
pub fn check(policy: &FallbackPolicy) -> ProviderWireReport {
    let mut report = ProviderWireReport::default();
    for (kind, attempts, expected) in expected_decisions() {
        let actual = policy.decide(kind, attempts);
        if actual != expected {
            report.problems.push(format!(
                "{kind:?} after {attempts} attempts: expected {expected:?}, got {actual:?}"
            ));
        }
        report.decisions.push((kind, attempts, actual));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_expected_decision_is_made() {
        let report = check(&FallbackPolicy::default());
        assert!(report.ok(), "{:?}", report.problems);
    }

    #[test]
    fn a_bad_request_is_terminal() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::BadRequest, 0),
            FallbackDecision::Fail
        );
    }

    #[test]
    fn refused_credentials_are_terminal() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::Unauthorized, 0),
            FallbackDecision::Fail
        );
    }

    #[test]
    fn a_busy_provider_is_retried_and_then_falls_back() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 0),
            FallbackDecision::RetrySame
        );
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 2),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_provider_that_is_down_goes_straight_to_the_fallback() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::Unavailable, 0),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_broken_stream_goes_to_the_fallback() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::StreamInterrupted, 0),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_policy_with_no_retries_falls_back_at_once() {
        let policy = FallbackPolicy { max_retries: 0 };
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 0),
            FallbackDecision::Fallback
        );
    }
}
