use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TuningPolicy {
    pub observation_window: usize,
    pub canary_clock_ms: u64,
    pub max_step_ratio: f64,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub at: i64,
    pub steps: usize,
    pub ok: bool,
}

impl Observation {
    pub fn new(at: i64, steps: usize, ok: bool) -> Self {
        Self { at, steps, ok }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuningAction {
    Apply,
    Defer,
    Refuse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningDecision {
    pub action: TuningAction,
    pub reason: String,
    pub baseline_steps: usize,
    pub candidate_steps: usize,
    pub step_ratio: f64,
    pub observations_used: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningInputs {
    pub observations: Vec<Observation>,
    pub candidate_path: String,
    pub candidate_steps: usize,
    pub protected_paths: Vec<String>,
    pub canary_healthy: Option<bool>,
    pub canary_healthy_since: Option<i64>,
    pub last_change_at: Option<i64>,
    pub audit_available: bool,
    pub now: i64,
}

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
