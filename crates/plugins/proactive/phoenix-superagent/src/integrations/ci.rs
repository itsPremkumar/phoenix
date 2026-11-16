use crate::ids;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const NAME_SEPARATOR: &str = "\u{1f}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Success,
    Failure,
    Neutral,
    Skipped,
    #[default]
    Pending,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CheckStatus {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub state: CheckState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CiSnapshot {
    #[serde(default)]
    pub checks: Vec<CheckStatus>,
}

pub fn failing_set(snapshot: &CiSnapshot) -> BTreeSet<String> {
    snapshot
        .checks
        .iter()
        .filter(|check| check.state == CheckState::Failure)
        .map(|check| check.name.clone())
        .collect()
}

pub fn fingerprint(failing: &BTreeSet<String>) -> String {
    let joined = failing
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(NAME_SEPARATOR);
    ids::key(&["ci", &joined])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CiBaseline {
    fingerprint: String,
    revision: u64,
    failing: BTreeSet<String>,
}

impl Default for CiBaseline {
    fn default() -> Self {
        Self {
            fingerprint: fingerprint(&BTreeSet::new()),
            revision: 0,
            failing: BTreeSet::new(),
        }
    }
}

impl CiBaseline {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn failing(&self) -> &BTreeSet<String> {
        &self.failing
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaselineStep {
    Initial {
        baseline: CiBaseline,
    },
    Unchanged,
    Changed {
        baseline: CiBaseline,
        newly_failing: Vec<String>,
        recovered: Vec<String>,
    },
}

pub fn next_baseline(prev: Option<&CiBaseline>, snapshot: &CiSnapshot) -> BaselineStep {
    let failing = failing_set(snapshot);
    let fingerprint = fingerprint(&failing);
    let Some(prev) = prev else {
        return BaselineStep::Initial {
            baseline: CiBaseline {
                fingerprint,
                revision: 1,
                failing,
            },
        };
    };
    if prev.fingerprint == fingerprint {
        return BaselineStep::Unchanged;
    }
    let newly_failing: Vec<String> = failing.difference(&prev.failing).cloned().collect();
    let recovered: Vec<String> = prev.failing.difference(&failing).cloned().collect();
    BaselineStep::Changed {
        baseline: CiBaseline {
            fingerprint,
            revision: prev.revision + 1,
            failing,
        },
        newly_failing,
        recovered,
    }
}

pub fn recovery_only_when_all_pass(prev_failing: &BTreeSet<String>, snapshot: &CiSnapshot) -> bool {
    !prev_failing.is_empty() && failing_set(snapshot).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(checks: &[(&str, CheckState)]) -> CiSnapshot {
        CiSnapshot {
            checks: checks
                .iter()
                .map(|(name, state)| CheckStatus {
                    name: (*name).into(),
                    state: *state,
                })
                .collect(),
        }
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).into()).collect()
    }

    fn initial(step: BaselineStep) -> CiBaseline {
        match step {
            BaselineStep::Initial { baseline } => baseline,
            other => panic!("expected Initial, got {other:?}"),
        }
    }

    #[test]
    fn check_state_serde_is_snake_case() {
        for (state, wire) in [
            (CheckState::Success, "success"),
            (CheckState::Failure, "failure"),
            (CheckState::Neutral, "neutral"),
            (CheckState::Skipped, "skipped"),
            (CheckState::Pending, "pending"),
            (CheckState::Stale, "stale"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), wire);
            let back: CheckState = serde_json::from_value(serde_json::json!(wire)).unwrap();
            assert_eq!(back, state);
        }
        let bad: Result<CheckState, _> = serde_json::from_value(serde_json::json!("exploded"));
        assert!(bad.is_err(), "unknown check state must be rejected");
    }

    #[test]
    fn snapshot_deserializes_with_defaults() {
        let snapshot: CiSnapshot = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(snapshot, CiSnapshot::default());
        assert!(snapshot.checks.is_empty());

        let check: CheckStatus =
            serde_json::from_value(serde_json::json!({ "name": "build" })).unwrap();
        assert_eq!(check.state, CheckState::Pending, "missing state is pending");
    }

    #[test]
    fn failing_set_contains_only_failures() {
        let snapshot = snap(&[
            ("build", CheckState::Failure),
            ("lint", CheckState::Success),
            ("docs", CheckState::Neutral),
            ("skipped-check", CheckState::Skipped),
            ("running", CheckState::Pending),
            ("old", CheckState::Stale),
            ("e2e", CheckState::Failure),
        ]);
        assert_eq!(failing_set(&snapshot), set(&["build", "e2e"]));
    }

    #[test]
    fn duplicate_names_collapse_and_any_failure_counts() {
        let snapshot = snap(&[
            ("build", CheckState::Success),
            ("build", CheckState::Failure),
        ]);
        assert_eq!(failing_set(&snapshot), set(&["build"]));
    }

    #[test]
    fn fingerprint_is_the_hashed_sorted_failing_set() {
        let fp = fingerprint(&set(&["zebra", "alpha", "mid"]));
        assert_eq!(
            fp,
            fingerprint(&set(&["alpha", "mid", "zebra"])),
            "input order must not matter"
        );
        assert_eq!(
            fp,
            ids::key(&["ci", "alpha\u{1f}mid\u{1f}zebra"]),
            "the documented algebra"
        );
        assert_ne!(
            fp,
            fingerprint(&set(&["alpha", "mid"])),
            "a set change must move the fingerprint"
        );
        assert_eq!(
            fingerprint(&set(&[])),
            ids::key(&["ci", ""]),
            "the empty set has a stable fingerprint"
        );
    }

    #[test]
    fn pending_never_moves_the_fingerprint() {
        let running = initial(next_baseline(
            None,
            &snap(&[("build", CheckState::Pending)]),
        ));
        let step = next_baseline(Some(&running), &snap(&[("build", CheckState::Success)]));
        assert_eq!(step, BaselineStep::Unchanged);

        let grew = next_baseline(Some(&running), &snap(&[("build", CheckState::Failure)]));
        assert!(
            matches!(grew, BaselineStep::Changed { .. }),
            "pending → failure is a real set change and fires"
        );
    }

    #[test]
    fn initial_baseline_emits_no_trigger() {
        let baseline = initial(next_baseline(
            None,
            &snap(&[("build", CheckState::Failure)]),
        ));
        assert_eq!(baseline.revision(), 1);
        assert_eq!(baseline.fingerprint(), fingerprint(&set(&["build"])));
        assert_eq!(baseline.failing(), &set(&["build"]));
    }

    #[test]
    fn unchanged_fingerprint_emits_nothing() {
        let baseline = initial(next_baseline(
            None,
            &snap(&[
                ("build", CheckState::Failure),
                ("lint", CheckState::Success),
            ]),
        ));
        let step = next_baseline(
            Some(&baseline),
            &snap(&[
                ("lint", CheckState::Pending),
                ("build", CheckState::Failure),
            ]),
        );
        assert_eq!(step, BaselineStep::Unchanged);
    }

    #[test]
    fn changed_step_diffs_both_directions_and_bumps_revision() {
        let baseline = initial(next_baseline(
            None,
            &snap(&[("build", CheckState::Failure)]),
        ));
        let step = next_baseline(
            Some(&baseline),
            &snap(&[
                ("build", CheckState::Success),
                ("lint", CheckState::Failure),
                ("e2e", CheckState::Failure),
            ]),
        );
        match step {
            BaselineStep::Changed {
                baseline,
                newly_failing,
                recovered,
            } => {
                assert_eq!(baseline.revision(), 2);
                assert_eq!(
                    newly_failing,
                    vec!["e2e".to_string(), "lint".to_string()],
                    "sorted newly failing names"
                );
                assert_eq!(recovered, vec!["build".to_string()]);
            }
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    #[test]
    fn flake_emits_twice_and_that_is_bounded_noise() {
        let first = initial(next_baseline(
            None,
            &snap(&[("flaky", CheckState::Failure)]),
        ));

        let second = match next_baseline(Some(&first), &snap(&[("flaky", CheckState::Success)])) {
            BaselineStep::Changed {
                baseline,
                newly_failing,
                recovered,
            } => {
                assert!(newly_failing.is_empty());
                assert_eq!(recovered, vec!["flaky".to_string()]);
                baseline
            }
            other => panic!("expected Changed (recovery), got {other:?}"),
        };

        match next_baseline(Some(&second), &snap(&[("flaky", CheckState::Failure)])) {
            BaselineStep::Changed {
                baseline,
                newly_failing,
                recovered,
            } => {
                assert_eq!(newly_failing, vec!["flaky".to_string()]);
                assert!(recovered.is_empty());
                assert_eq!(baseline.revision(), 3);
            }
            other => panic!("expected Changed (re-flake), got {other:?}"),
        }
    }

    #[test]
    fn recovery_only_when_all_pass_rule() {
        let all_pass = snap(&[
            ("build", CheckState::Success),
            ("lint", CheckState::Skipped),
        ]);
        let still_failing = snap(&[
            ("build", CheckState::Failure),
            ("lint", CheckState::Success),
        ]);

        assert!(!recovery_only_when_all_pass(&set(&[]), &all_pass));
        assert!(!recovery_only_when_all_pass(
            &set(&["build"]),
            &still_failing
        ));
        assert!(recovery_only_when_all_pass(
            &set(&["build", "lint"]),
            &all_pass
        ));
        assert!(!recovery_only_when_all_pass(
            &set(&["build", "lint"]),
            &still_failing
        ));
    }

    #[test]
    fn ci_baseline_roundtrips_with_defaults() {
        let back: CiBaseline = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(back, CiBaseline::default());
        assert_eq!(back.revision(), 0);
        assert_eq!(back.fingerprint(), fingerprint(&set(&[])));
        assert!(back.failing().is_empty());

        let baseline = initial(next_baseline(
            None,
            &snap(&[("build", CheckState::Failure)]),
        ));
        let json = serde_json::to_value(&baseline).unwrap();
        let back: CiBaseline = serde_json::from_value(json).unwrap();
        assert_eq!(back, baseline);

        let legacy: CiBaseline = serde_json::from_value(serde_json::json!({
            "fingerprint": "abc",
            "revision": 4,
        }))
        .unwrap();
        assert_eq!(legacy.fingerprint(), "abc");
        assert_eq!(legacy.revision(), 4);
        assert!(legacy.failing().is_empty());
    }
}
