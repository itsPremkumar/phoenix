use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TuningPolicy {
    pub observation_window: usize,
    pub canary_clock_ms: u64,
    pub max_step_ratio: f64,
    pub cooldown_ms: u64,
}

impl TuningPolicy {
    /// The widest step ratio a policy may authorize.
    ///
    /// The request body is experimental input, not authority over the
    /// production limit: a caller can make the policy stricter, never looser.
    pub const MAX_ALLOWED_STEP_RATIO: f64 = 1.25;
    /// The largest observation window the decision will read.
    pub const MAX_OBSERVATION_WINDOW: usize = 200;
    /// The shortest canary clock a policy may configure, so a request cannot
    /// skip the canary stabilization period.
    pub const MIN_CANARY_CLOCK_MS: u64 = 60_000;
    /// The shortest cooldown a policy may configure, so a request cannot
    /// authorize back-to-back changes.
    pub const MIN_COOLDOWN_MS: u64 = 60_000;

    /// Check the policy against the production bounds.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.observation_window == 0 {
            return Err("the observation window must be at least one".into());
        }
        if self.observation_window > Self::MAX_OBSERVATION_WINDOW {
            return Err(format!(
                "the observation window {} exceeds the {} limit",
                self.observation_window,
                Self::MAX_OBSERVATION_WINDOW
            ));
        }
        if !self.max_step_ratio.is_finite() || self.max_step_ratio <= 0.0 {
            return Err(format!(
                "the maximum step ratio {} is not a positive number",
                self.max_step_ratio
            ));
        }
        if self.max_step_ratio > Self::MAX_ALLOWED_STEP_RATIO {
            return Err(format!(
                "the maximum step ratio {:.2} exceeds the {:.2} production limit",
                self.max_step_ratio,
                Self::MAX_ALLOWED_STEP_RATIO
            ));
        }
        if self.canary_clock_ms < Self::MIN_CANARY_CLOCK_MS {
            return Err(format!(
                "the canary clock {} ms is shorter than the {} ms minimum",
                self.canary_clock_ms,
                Self::MIN_CANARY_CLOCK_MS
            ));
        }
        if self.cooldown_ms < Self::MIN_COOLDOWN_MS {
            return Err(format!(
                "the cooldown {} ms is shorter than the {} ms minimum",
                self.cooldown_ms,
                Self::MIN_COOLDOWN_MS
            ));
        }
        Ok(())
    }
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

/// The median step count, which a single pathological run cannot skew.
fn median_steps(steps: &[usize]) -> Option<usize> {
    if steps.is_empty() {
        return None;
    }
    let mut sorted = steps.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied()
}

/// What the observation window says about the current step baseline.
#[derive(Debug)]
struct StepEvidence {
    failed: usize,
    healthy: Vec<usize>,
    baseline_steps: usize,
    step_ratio: f64,
}

impl StepEvidence {
    fn from_window(window: &[&Observation], candidate_steps: usize) -> Self {
        let failed = window.iter().filter(|observation| !observation.ok).count();
        let healthy: Vec<usize> = window
            .iter()
            .filter(|observation| observation.ok)
            .map(|observation| observation.steps)
            .collect();
        let baseline_steps = median_steps(&healthy).unwrap_or(0);
        let step_ratio = if baseline_steps == 0 {
            if candidate_steps == 0 {
                0.0
            } else {
                f64::INFINITY
            }
        } else {
            candidate_steps as f64 / baseline_steps as f64
        };
        Self {
            failed,
            healthy,
            baseline_steps,
            step_ratio,
        }
    }

    /// Why the window cannot support a tuning decision, if it cannot.
    fn refusal(&self, policy: &TuningPolicy, observations_used: usize) -> Option<String> {
        if self.failed > 0 {
            return Some(format!(
                "{} of the {observations_used} recent runs failed; a setting is never tuned on \
                 failed evidence",
                self.failed
            ));
        }
        if self.healthy.is_empty() {
            return Some(
                "the window has no healthy observation, so there is no step baseline to tune \
                 against"
                    .into(),
            );
        }
        if self.baseline_steps == 0 {
            return Some(
                "the healthy observations recorded no steps, so there is no baseline to tune \
                 against"
                    .into(),
            );
        }
        let min_steps = self
            .healthy
            .iter()
            .copied()
            .min()
            .unwrap_or(self.baseline_steps);
        let max_steps = self
            .healthy
            .iter()
            .copied()
            .max()
            .unwrap_or(self.baseline_steps);
        let baseline = self.baseline_steps as f64;
        if max_steps as f64 > baseline * policy.max_step_ratio
            || baseline > min_steps as f64 * policy.max_step_ratio
        {
            return Some(format!(
                "the healthy observations are inconsistent: steps range from {min_steps} to \
                 {max_steps} around a {}-step baseline, which is wider than the {:.2} bound",
                self.baseline_steps, policy.max_step_ratio
            ));
        }
        None
    }
}

/// Decide whether a proposed setting may be applied.
///
/// Fails closed: a missing canary, an unwritable audit trail, a policy outside
/// the production bounds, failed or inconsistent observations and a candidate
/// beyond the step bound are all refused rather than applied.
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
    let evidence = StepEvidence::from_window(&window, inputs.candidate_steps);

    let decision = |action: TuningAction, reason: String| TuningDecision {
        action,
        reason,
        baseline_steps: evidence.baseline_steps,
        candidate_steps: inputs.candidate_steps,
        step_ratio: evidence.step_ratio,
        observations_used,
    };

    if let Err(reason) = policy.validate() {
        return decision(
            TuningAction::Refuse,
            format!("the tuning policy exceeds the permitted bounds: {reason}"),
        );
    }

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

    if let Some(reason) = evidence.refusal(policy, observations_used) {
        return decision(TuningAction::Refuse, reason);
    }

    if let Some(last) = inputs.last_change_at {
        let since = i128::from(inputs.now) - i128::from(last);
        if since < i128::from(policy.cooldown_ms) {
            return decision(
                TuningAction::Defer,
                format!(
                    "the cooldown has not elapsed: {since} ms since the last change, {} ms needed",
                    policy.cooldown_ms
                ),
            );
        }
    }

    match inputs.canary_healthy_since {
        None => {
            return decision(
                TuningAction::Defer,
                "the canary has no healthy-since time, so the clock cannot be read".into(),
            )
        }
        Some(since) => {
            let elapsed = i128::from(inputs.now) - i128::from(since);
            if elapsed < i128::from(policy.canary_clock_ms) {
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

    if !evidence.step_ratio.is_finite() || evidence.step_ratio > policy.max_step_ratio {
        return decision(
            TuningAction::Refuse,
            format!(
                "the candidate takes {:.2} times the baseline's steps, which is above the {:.2} limit",
                evidence.step_ratio, policy.max_step_ratio
            ),
        );
    }

    decision(
        TuningAction::Apply,
        format!(
            "the canary has been healthy for the clock, the cooldown has elapsed and the step ratio {:.2} is within the limit",
            evidence.step_ratio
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
            canary_clock_ms: TuningPolicy::MIN_CANARY_CLOCK_MS,
            max_step_ratio: 1.25,
            cooldown_ms: TuningPolicy::MIN_COOLDOWN_MS,
        }
    }

    #[test]
    fn a_healthy_canary_and_a_small_change_is_applied() {
        let decision = decide(&policy(), &inputs());
        assert_eq!(decision.action, TuningAction::Apply);
        assert_eq!(decision.baseline_steps, 100);
        assert_eq!(decision.step_ratio, 1.0);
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
    fn an_unhealthy_canary_fails_closed() {
        let mut inputs = inputs();
        inputs.canary_healthy = Some(false);
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("unhealthy"));
    }

    #[test]
    fn an_unwritable_audit_fails_closed() {
        let mut inputs = inputs();
        inputs.audit_available = false;
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Refuse);
    }

    #[test]
    fn no_healthy_observation_is_refused() {
        let mut inputs = inputs();
        inputs.observations = Vec::new();
        inputs.candidate_steps = 0;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("no healthy observation"));
        assert_eq!(decision.observations_used, 0);
    }

    #[test]
    fn failed_runs_are_refused_not_averaged_away() {
        let mut inputs = inputs();
        inputs.observations = vec![
            Observation::new(0, 100, true),
            Observation::new(1, 10_000, false),
            Observation::new(2, 100, true),
        ];
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("failed"), "{}", decision.reason);
    }

    #[test]
    fn a_failed_run_outside_the_window_does_not_block() {
        let mut policy = policy();
        policy.observation_window = 2;
        let mut inputs = inputs();
        inputs.observations = vec![
            Observation::new(0, 10_000, false),
            Observation::new(1, 100, true),
            Observation::new(2, 100, true),
        ];
        assert_eq!(decide(&policy, &inputs).action, TuningAction::Apply);
    }

    #[test]
    fn inconsistent_healthy_observations_are_refused() {
        let mut inputs = inputs();
        inputs.observations = vec![
            Observation::new(0, 100, true),
            Observation::new(1, 100, true),
            Observation::new(2, 10_000, true),
        ];
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(
            decision.reason.contains("inconsistent"),
            "{}",
            decision.reason
        );
    }

    #[test]
    fn an_outlier_below_the_baseline_is_refused() {
        let mut inputs = inputs();
        inputs.observations = vec![
            Observation::new(0, 10, true),
            Observation::new(1, 100, true),
            Observation::new(2, 100, true),
        ];
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(
            decision.reason.contains("inconsistent"),
            "{}",
            decision.reason
        );
    }

    #[test]
    fn a_zero_step_baseline_is_refused() {
        let mut inputs = inputs();
        inputs.observations = vec![Observation::new(0, 0, true), Observation::new(1, 0, true)];
        inputs.candidate_steps = 0;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(
            decision.reason.contains("no baseline"),
            "{}",
            decision.reason
        );
    }

    #[test]
    fn the_cooldown_defers_the_change() {
        let mut inputs = inputs();
        inputs.last_change_at = Some(inputs.now - 500);
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Defer);
        assert!(decision.reason.contains("cooldown"));
    }

    #[test]
    fn a_future_change_time_still_defers() {
        let mut inputs = inputs();
        inputs.last_change_at = Some(inputs.now + 10_000);
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Defer);
    }

    #[test]
    fn the_canary_clock_defers_the_change() {
        let mut inputs = inputs();
        inputs.canary_healthy_since = Some(inputs.now - 500);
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
    fn a_policy_above_the_production_bounds_is_refused() {
        let mut policy = policy();
        policy.max_step_ratio = TuningPolicy::MAX_ALLOWED_STEP_RATIO + 0.25;
        let decision = decide(&policy, &inputs());
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("policy"), "{}", decision.reason);
    }

    #[test]
    fn a_policy_without_a_cooldown_or_canary_clock_is_refused() {
        let mut no_cooldown = policy();
        no_cooldown.cooldown_ms = 0;
        assert_eq!(decide(&no_cooldown, &inputs()).action, TuningAction::Refuse);

        let mut no_clock = policy();
        no_clock.canary_clock_ms = 0;
        assert_eq!(decide(&no_clock, &inputs()).action, TuningAction::Refuse);
    }

    #[test]
    fn a_non_finite_step_ratio_bound_is_refused() {
        let mut policy = policy();
        policy.max_step_ratio = f64::NAN;
        assert_eq!(decide(&policy, &inputs()).action, TuningAction::Refuse);
    }

    #[test]
    fn a_protected_path_covers_what_is_under_it() {
        assert!(path_matches("/etc", "/etc/passwd"));
        assert!(!path_matches("/etc", "/etcetera/passwd"));
    }
}
