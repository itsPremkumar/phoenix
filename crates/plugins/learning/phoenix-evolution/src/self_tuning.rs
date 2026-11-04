//! The self-tuning policy.
//!
//! Tuning the runtime at runtime is the most dangerous thing Phoenix can do, because a
//! bad change to the runtime is a change to the thing that is supposed to notice the
//! change was bad. The policy is therefore narrow and fails closed:
//!
//! * **A bounded observation window.** Only the last few observations are read. A
//!   decision made from an unbounded window is a decision made from history.
//! * **A canary clock.** The canary has to have been healthy for a while before
//!   anything changes.
//! * **A maximum step ratio.** The candidate may not take materially more steps than
//!   the baseline.
//! * **A cooldown.** After a change, nothing else changes for a while.
//! * **Protected paths are refused**, even when the operator asked for it. A path the
//!   operator has declared untouchable is not touchable by the operator either.
//! * **An unavailable canary, health check or audit fails closed.** If Phoenix cannot
//!   see whether it is well, it does not change.

use serde::{Deserialize, Serialize};

/// The policy the tuner runs under.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TuningPolicy {
    /// How many observations the decision reads.
    pub observation_window: usize,
    /// How long the canary has to have been healthy, in milliseconds.
    pub canary_clock_ms: u64,
    /// The largest step ratio the candidate may show against the baseline.
    pub max_step_ratio: f64,
    /// How long to wait after a change, in milliseconds.
    pub cooldown_ms: u64,
}

impl Default for TuningPolicy {
    fn default() -> Self {
        Self {
            observation_window: 20,
            canary_clock_ms: 300_000,
            max_step_ratio: 1.25,
            cooldown_ms: 900_000,
        }
    }
}

/// One observation of the runtime's behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    /// When it was taken, in milliseconds since the epoch.
    pub at: i64,
    /// How many steps the run took.
    pub steps: usize,
    /// Whether the run was healthy.
    pub ok: bool,
}

impl Observation {
    /// An observation.
    pub fn new(at: i64, steps: usize, ok: bool) -> Self {
        Self { at, steps, ok }
    }
}

/// What the tuner decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuningAction {
    /// The change may be made.
    Apply,
    /// The change waits: the clock, the cooldown or the window says so.
    Defer,
    /// The change must not be made.
    Refuse,
}

/// The decision the tuner made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningDecision {
    /// What to do.
    pub action: TuningAction,
    /// Why.
    pub reason: String,
    /// The baseline step count the ratio was measured against.
    pub baseline_steps: usize,
    /// The candidate's step count.
    pub candidate_steps: usize,
    /// The ratio of the two.
    pub step_ratio: f64,
    /// How many observations were read.
    pub observations_used: usize,
}

/// The state the tuner reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningInputs {
    /// The observations, oldest first.
    pub observations: Vec<Observation>,
    /// The path the change would touch.
    pub candidate_path: String,
    /// How many steps the candidate would take.
    pub candidate_steps: usize,
    /// The paths that may never be changed by the tuner.
    pub protected_paths: Vec<String>,
    /// Whether the canary is healthy. `None` means it cannot be seen.
    pub canary_healthy: Option<bool>,
    /// When the canary became healthy, in milliseconds since the epoch.
    pub canary_healthy_since: Option<i64>,
    /// When the last change was made, in milliseconds since the epoch.
    pub last_change_at: Option<i64>,
    /// Whether the audit trail is available. `false` means it cannot be written.
    pub audit_available: bool,
    /// Now, in milliseconds since the epoch.
    pub now: i64,
}

/// Decide whether a self-tuning change may be made.
pub fn decide(policy: &TuningPolicy, inputs: &TuningInputs) -> TuningDecision {
    let window: Vec<&Observation> = inputs
        .observations
        .iter()
        .rev()
        .take(policy.observation_window.max(1))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let observations_used = window.len();

    // The baseline is the mean of the healthy observations in the window: the steps the
    // runtime normally takes.
    let healthy: Vec<usize> = window
        .iter()
        .filter(|observation| observation.ok)
        .map(|observation| observation.steps)
        .collect();
    let baseline_steps = if healthy.is_empty() {
        0
    } else {
        healthy.iter().sum::<usize>() / healthy.len()
    };
    let step_ratio = if baseline_steps == 0 {
        if inputs.candidate_steps == 0 {
            0.0
        } else {
            f64::INFINITY
        }
    } else {
        inputs.candidate_steps as f64 / baseline_steps as f64
    };

    let mut decision = |action: TuningAction, reason: String| TuningDecision {
        action,
        reason,
        baseline_steps,
        candidate_steps: inputs.candidate_steps,
        step_ratio,
        observations_used,
    };

    // A protected path is refused, whatever the operator asked for.
    if inputs
        .protected_paths
        .iter()
        .any(|protected| path_matches(protected, &inputs.candidate_path))
    {
        return decision(
            TuningAction::Refuse,
            format!(
                "`{}` is a protected path; the tuner never changes it, whoever asked",
                inputs.candidate_path
            ),
        );
    }

    // An unseen canary, an unwritable audit and an unseen health check fail closed.
    match inputs.canary_healthy {
        None => {
            return decision(
                TuningAction::Refuse,
                "the canary's health cannot be seen, so nothing may change".into(),
            )
        }
        Some(false) => {
            return decision(
                TuningAction::Refuse,
                "the canary is unhealthy, so nothing may change".into(),
            )
        }
        Some(true) => {}
    }
    if !inputs.audit_available {
        return decision(
            TuningAction::Refuse,
            "the audit trail cannot be written, so nothing may change".into(),
        );
    }

    // The cooldown.
    if let Some(last) = inputs.last_change_at {
        let since = inputs.now - last;
        if since < policy.cooldown_ms as i64 {
            return decision(
                TuningAction::Defer,
                format!(
                    "the cooldown has not elapsed: {since} ms since the last change, {} ms needed",
                    policy.cooldown_ms
                ),
            );
        }
    }

    // The canary clock.
    if policy.canary_clock_ms > 0 {
        match inputs.canary_healthy_since {
            None => {
                return decision(
                    TuningAction::Defer,
                    "the canary has no healthy-since time, so the clock cannot be read".into(),
                )
            }
            Some(since) => {
                let elapsed = inputs.now - since;
                if elapsed < policy.canary_clock_ms as i64 {
                    return decision(
                        TuningAction::Defer,
                        format!(
                            "the canary has been healthy for {elapsed} ms, which is short of the {} ms clock",
                            policy.canary_clock_ms
                        ),
                    );
                }
            }
        }
    }

    // The step ratio.
    if step_ratio > policy.max_step_ratio {
        return decision(
            TuningAction::Refuse,
            format!(
                "the candidate takes {step_ratio:.2} times the baseline's steps, which is above the {:.2} limit",
                policy.max_step_ratio
            ),
        );
    }

    decision(
        TuningAction::Apply,
        format!(
            "the canary has been healthy for the clock, the cooldown has elapsed and the step ratio {step_ratio:.2} is within the limit"
        ),
    )
}

/// Whether a protected path covers a path.
///
/// A protected path covers itself and everything under it. The comparison is on the
/// path's separators, so `/etc` does not cover `/etcetera`.
fn path_matches(protected: &str, path: &str) -> bool {
    let protected = protected
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    let path = path.trim().replace('\\', "/").to_lowercase();
    if protected.is_empty() {
        return false;
    }
    path == protected || path.starts_with(&format!("{protected}/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> TuningInputs {
        TuningInputs {
            observations: vec![
                Observation::new(0, 100, true),
                Observation::new(1, 100, true),
            ],
            candidate_path: "crates/kernel/phoenix-core/src/lib.rs".into(),
            candidate_steps: 100,
            protected_paths: vec!["crates/compat/security/phoenix-identity".into()],
            canary_healthy: Some(true),
            canary_healthy_since: Some(0),
            last_change_at: None,
            audit_available: true,
            now: 1_000_000,
        }
    }

    fn policy() -> TuningPolicy {
        TuningPolicy {
            observation_window: 10,
            canary_clock_ms: 1_000,
            max_step_ratio: 1.25,
            cooldown_ms: 1_000,
        }
    }

    #[test]
    fn a_healthy_canary_and_a_small_change_is_applied() {
        let decision = decide(&policy(), &inputs());
        assert_eq!(decision.action, TuningAction::Apply);
    }

    #[test]
    fn a_protected_path_is_refused_even_when_everything_else_is_fine() {
        let mut inputs = inputs();
        inputs.candidate_path = "crates/compat/security/phoenix-identity/src/lib.rs".into();
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("protected path"));
    }

    #[test]
    fn an_unseen_canary_fails_closed() {
        let mut inputs = inputs();
        inputs.canary_healthy = None;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("cannot be seen"));
    }

    #[test]
    fn an_unwritable_audit_fails_closed() {
        let mut inputs = inputs();
        inputs.audit_available = false;
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Refuse);
    }

    #[test]
    fn the_cooldown_defers_the_change() {
        let mut inputs = inputs();
        // Halfway into the cooldown: the last change was 500 ms ago and the
        // cooldown asks for 1 000 ms of quiet.
        inputs.last_change_at = Some(999_500);
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Defer);
        assert!(decision.reason.contains("cooldown"));
    }

    #[test]
    fn the_canary_clock_defers_the_change() {
        let mut inputs = inputs();
        inputs.canary_healthy_since = Some(999_500);
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Defer);
    }

    #[test]
    fn a_candidate_that_takes_many_more_steps_is_refused() {
        let mut inputs = inputs();
        inputs.candidate_steps = 500;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("steps"));
    }

    #[test]
    fn only_the_window_is_read() {
        let mut inputs = inputs();
        inputs.observations = (0..50).map(|i| Observation::new(i, 100, true)).collect();
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.observations_used, 10);
    }

    #[test]
    fn a_protected_path_covers_what_is_under_it() {
        assert!(path_matches("/etc", "/etc/passwd"));
        assert!(!path_matches("/etc", "/etcetera/passwd"));
    }
}
