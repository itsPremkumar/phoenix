use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackDecision {
    RetrySame,
    Fallback,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    RateLimited,
    Unavailable,
    BadRequest,
    StreamInterrupted,
    Timeout,
    Unauthorized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackPolicy {
    pub max_retries: u32,
}

impl Default for FallbackPolicy {
    fn default() -> Self {
        Self { max_retries: 2 }
    }
}

impl FallbackPolicy {
    pub fn decide(&self, kind: FailureKind, attempts: u32) -> FallbackDecision {
        match kind {
            FailureKind::BadRequest => FallbackDecision::Fail,
            FailureKind::Unauthorized => FallbackDecision::Fail,
            FailureKind::Timeout => {
                if attempts < self.max_retries {
                    FallbackDecision::RetrySame
                } else {
                    FallbackDecision::Fallback
                }
            }
            FailureKind::RateLimited => {
                if attempts < self.max_retries {
                    FallbackDecision::RetrySame
                } else {
                    FallbackDecision::Fallback
                }
            }
            FailureKind::Unavailable | FailureKind::StreamInterrupted => FallbackDecision::Fallback,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderWireReport {
    pub decisions: Vec<(FailureKind, u32, FallbackDecision)>,
    pub problems: Vec<String>,
}

impl ProviderWireReport {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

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
