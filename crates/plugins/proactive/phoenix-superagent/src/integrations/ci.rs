//! CI fingerprint triggers (plan §5.B B7) — the CI half of the GitHub
//! source's trigger set (plan §5.D D2 "PR/CI/branch-CI fingerprint
//! triggers").
//!
//! The plan's rule: **CI triggers fire on fingerprint change only** — a
//! snapshot of the failing check-runs/statuses is hashed; *a change after
//! baseline* emits a trigger, and recovery reports once when everything
//! passes. No flake-spam.
//!
//! The mechanics, all pure:
//!
//! * [`failing_set`] reduces a [`CiSnapshot`] to the set of check names
//!   whose state is [`CheckState::Failure`]. Every other state is excluded —
//!   including [`CheckState::Pending`]: an in-flight check has no outcome
//!   yet. Because the fingerprint is derived from the failing set **only**,
//!   a pending check also never changes the fingerprint: pending→failure
//!   fires (the set grew), pending→success does not (the set is unchanged),
//!   and a run that is merely still running emits nothing.
//! * [`fingerprint`] hashes that set deterministically via
//!   [`crate::ids::key`], so the same failing set always yields the same
//!   fingerprint regardless of the order checks arrived in.
//! * [`next_baseline`] steps the stored [`CiBaseline`]: the first
//!   observation *establishes* the baseline (no trigger — the plan fires on
//!   a change *after* baseline, and there is nothing to diff the first
//!   snapshot against); an unchanged fingerprint emits nothing; a changed
//!   fingerprint yields the new baseline plus the sorted `newly_failing` /
//!   `recovered` name lists.
//! * [`recovery_only_when_all_pass`] gates the plan's "recovery reports once
//!   when all pass": recovery is reportable only when the previous failing
//!   set was non-empty and the new one is empty. Partial recoveries are
//!   ordinary fingerprint changes, not recovery reports.
//!
//! **Accepted noise.** A flake (failure → success → failure of the same
//! check) still produces two fingerprint changes and therefore two triggers.
//! The plan accepts this: the fingerprint rule bounds the noise to *changes
//! of the failing set* — e.g. a flaky check among other already-failing
//! checks (`{a, b} → {a} → {a, b}`) fires only on those two transitions, and
//! state churn that does not change the set (pending, stale, a re-run of an
//! already-failing check) never fires at all.

use crate::ids;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Separator joined between the sorted failing names before hashing.
///
/// The same unit separator [`crate::ids::key`] places between its own parts,
/// so a fingerprint collision would require a check name containing the
/// byte — GitHub check names never do.
const NAME_SEPARATOR: &str = "\u{1f}";

/// The outcome of one CI check-run or commit status, as reported by GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// The check passed.
    Success,
    /// The check failed — the only state that enters the failing set and
    /// the fingerprint.
    Failure,
    /// The check completed without passing or failing (e.g. disabled by
    /// configuration).
    Neutral,
    /// The check was skipped.
    Skipped,
    /// The check is still running, or its outcome is unknown (which is how
    /// the serde default reads a malformed record). Never enters the
    /// failing set, so it can never fire a trigger on its own.
    #[default]
    Pending,
    /// GitHub marked the run stale (a newer commit superseded it).
    Stale,
}

/// One named check at one point in time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CheckStatus {
    /// The check's name (check-run name or commit-status context).
    #[serde(default)]
    pub name: String,
    /// The check's outcome.
    #[serde(default)]
    pub state: CheckState,
}

/// A snapshot of every CI check on a ref, assembled by the source plugin at
/// one poll instant. Pure data.
///
/// The ordering of [`CiSnapshot::checks`] is irrelevant to every decision in
/// this module: decisions depend on the failing *set* only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CiSnapshot {
    /// Every known check and its state. Duplicate names collapse in the
    /// failing set: a name is failing if *any* of its entries is
    /// [`CheckState::Failure`].
    #[serde(default)]
    pub checks: Vec<CheckStatus>,
}

/// The set of failing check names (plan B7 "snapshot of failing
/// check-runs + statuses").
///
/// Only [`CheckState::Failure`] enters the set. `Success`, `Neutral`,
/// `Skipped`, and `Stale` are done-or-irrelevant; `Pending` is deliberately
/// excluded — an unfinished check has no outcome yet, and (the fingerprint
/// being the failing set only) a pending check can never change the
/// fingerprint, so merely-slow CI never emits a trigger.
pub fn failing_set(snapshot: &CiSnapshot) -> BTreeSet<String> {
    snapshot
        .checks
        .iter()
        .filter(|check| check.state == CheckState::Failure)
        .map(|check| check.name.clone())
        .collect()
}

/// The CI fingerprint: [`crate::ids::key`] over the domain tag `"ci"` and
/// the sorted failing names joined with [`NAME_SEPARATOR`].
///
/// Deterministic in the set only — order-independent and clock-free — so the
/// same failing set always compares equal, and any change to the set (and
/// nothing else) changes the fingerprint.
pub fn fingerprint(failing: &BTreeSet<String>) -> String {
    let joined = failing
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(NAME_SEPARATOR);
    ids::key(&["ci", &joined])
}

/// The durable CI baseline for one ref, stored by the source plugin between
/// polls (plan B7 "a change after baseline emits a trigger").
///
/// Three things live here:
///
/// * `fingerprint` — the change detector the next snapshot is compared
///   against.
/// * `revision` — starts at 1 on the first observation and increments on
///   every fingerprint change, so consumers can order baselines and detect
///   lost updates. The [`Default`] value is the synthetic "nothing ever
///   observed" baseline: the empty-set fingerprint at revision 0.
/// * `failing` — the exact failing set this baseline was taken at. This is
///   the one deliberate extension of the plan sketch: a hash cannot be
///   inverted into names, so without the stored set the plan's
///   `newly_failing` / `recovered` diff would be impossible. It rides along
///   with the baseline (serde-defaulted, so a baseline serialized without it
///   still reads back as an empty set).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CiBaseline {
    /// The fingerprint this baseline was taken at.
    fingerprint: String,
    /// Monotonic counter of observed fingerprint changes (1 = first
    /// observation, 0 = the synthetic default).
    revision: u64,
    /// The failing set at baseline time — the "old set" the next snapshot is
    /// diffed against in [`next_baseline`].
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
    /// The baseline's fingerprint.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The baseline's revision (1 on first observation, +1 per change).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The failing set this baseline was taken at.
    pub fn failing(&self) -> &BTreeSet<String> {
        &self.failing
    }
}

/// What one poll of CI state means against the previous baseline (plan B7).
///
/// Transient decision output: the caller persists the carried
/// [`CiBaseline`] and turns [`BaselineStep::Changed`] into a trigger; the
/// step itself is never stored, so it carries no serde impl.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaselineStep {
    /// First observation of this ref: the baseline is established and **no
    /// trigger fires** — the plan fires on a change *after* baseline, and
    /// there is nothing to diff the first snapshot against.
    Initial {
        /// The baseline to store.
        baseline: CiBaseline,
    },
    /// The fingerprint is unchanged: no trigger; keep the previous baseline.
    Unchanged,
    /// The fingerprint changed after baseline: emit one trigger carrying the
    /// sorted diff, and store the new baseline.
    Changed {
        /// The new baseline to store (revision = previous + 1).
        baseline: CiBaseline,
        /// Names now failing that were not failing at the previous baseline
        /// (sorted).
        newly_failing: Vec<String>,
        /// Names failing at the previous baseline that no longer fail
        /// (sorted). A recovery *report* additionally requires
        /// [`recovery_only_when_all_pass`].
        recovered: Vec<String>,
    },
}

/// Step the CI baseline against a fresh snapshot (plan B7).
///
/// `prev` is the previously stored baseline (`None` = never observed); see
/// [`BaselineStep`] for the three outcomes.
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
    // Compute the diff before `failing` moves into the new baseline.
    // `BTreeSet::difference` yields both sides in sorted order, so the
    // trigger payload is stable without a re-sort.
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

/// Whether CI "recovery" is reportable now (plan B7: "recovery reports once
/// when all pass").
///
/// True only when the previous failing set was **non-empty** — there is
/// something to have recovered from — and the snapshot's failing set is now
/// **empty** — everything passes. Partial recoveries (some checks still
/// failing) are ordinary fingerprint changes ([`next_baseline`] →
/// [`BaselineStep::Changed`]), never recovery reports; and a baseline that
/// never saw a failure reports nothing when checks merely stay green.
pub fn recovery_only_when_all_pass(prev_failing: &BTreeSet<String>, snapshot: &CiSnapshot) -> bool {
    !prev_failing.is_empty() && failing_set(snapshot).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a snapshot from `(name, state)` pairs.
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

    /// Build a failing set from names.
    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).into()).collect()
    }

    /// Unwrap an [`Initial`] step, panicking otherwise.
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

    /// Snapshot and check-status serde defaults: a missing state reads as
    /// `Pending`, the never-firing default.
    #[test]
    fn snapshot_deserializes_with_defaults() {
        let snapshot: CiSnapshot = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(snapshot, CiSnapshot::default());
        assert!(snapshot.checks.is_empty());

        let check: CheckStatus =
            serde_json::from_value(serde_json::json!({ "name": "build" })).unwrap();
        assert_eq!(check.state, CheckState::Pending, "missing state is pending");
    }

    /// Only `Failure` enters the failing set; every other state — including
    /// `Pending` — is excluded.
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

    /// A repeated name is failing if any of its entries failed.
    #[test]
    fn duplicate_names_collapse_and_any_failure_counts() {
        let snapshot = snap(&[
            ("build", CheckState::Success),
            ("build", CheckState::Failure),
        ]);
        assert_eq!(failing_set(&snapshot), set(&["build"]));
    }

    /// The fingerprint is the sorted failing set hashed: order-independent,
    /// set-sensitive, and pinned to the `ids::key` algebra.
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

    /// End-to-end pending rule: pending → success (same empty failing set)
    /// is `Unchanged`, so a merely-slow run emits nothing; only the
    /// pending → failure transition (a set change) can fire.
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

    /// The first observation establishes the baseline (revision 1) and emits
    /// no trigger — the plan fires on a change *after* baseline.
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

    /// The same failing set — arrived in a different order, with unrelated
    /// non-failing states churned — is `Unchanged` and emits nothing.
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

    /// A set change diffs both directions: newly failing and recovered are
    /// sorted, and the revision increments.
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

    /// A flake (failure → success → failure of the same check) emits twice:
    /// accepted noise, bounded by the fingerprint rule to genuine changes of
    /// the failing set (module docs).
    #[test]
    fn flake_emits_twice_and_that_is_bounded_noise() {
        let first = initial(next_baseline(
            None,
            &snap(&[("flaky", CheckState::Failure)]),
        ));

        // Failure → success: one Changed step (recovery of the check).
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

        // Success → failure again: a second Changed step. Two triggers for
        // one flake — accepted per the plan; nothing fires in between for
        // pending/stale churn.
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

    /// Recovery is reportable only when the previous set had failures and
    /// the new snapshot is all green.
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

        // Nothing to recover from.
        assert!(!recovery_only_when_all_pass(&set(&[]), &all_pass));
        // Still failing.
        assert!(!recovery_only_when_all_pass(
            &set(&["build"]),
            &still_failing
        ));
        // The real thing.
        assert!(recovery_only_when_all_pass(
            &set(&["build", "lint"]),
            &all_pass
        ));
        // Partial recovery is an ordinary fingerprint change, not recovery.
        assert!(!recovery_only_when_all_pass(
            &set(&["build", "lint"]),
            &still_failing
        ));
    }

    /// Baseline serde: the default reads back as the synthetic empty-set
    /// baseline (revision 0), and a real baseline roundtrips with its
    /// failing set intact.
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

        // A baseline serialized before the `failing` field existed (no
        // field on the wire) still deserializes with an empty set.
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
