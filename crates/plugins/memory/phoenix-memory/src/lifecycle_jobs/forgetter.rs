//! The forgetter (Wave-4 job 5): Ebbinghaus with a salience lever.
//!
//! The forgetting rule, in one line: **a record fades when nothing reaches for
//! it past its half-life — and important records have longer half-lives.**
//!
//! Concretely, per candidate record:
//!
//! ```text
//! effective_half_life = half_life_days * (1 + salience_extension * salience)
//! forget              = reinforcement == 0  AND  age_days > effective_half_life
//! ```
//!
//! * `age_days` anchors on the record's creation (the substrate's reinforcement
//!   window already pre-filters the candidate list to un-recalled rows, so the
//!   anchor is "written and never recalled since").
//! * `salience` (the affect layer's `[0, 1]` weight) extends the half-life
//!   linearly: with the default `salience_extension = 1.0` a maximally salient
//!   record lives twice as long as a flat one. An error-marked memory outlives
//!   an equally old neutral one — the W2.3 gate.
//! * A record with ANY reinforcement inside the window is kept and refreshed
//!   ([`SubstrateApi::touch`] moves its decay anchor): use it or lose it, and
//!   using it resets the clock.
//! * `min_keep` is the floor: the pass never drops the owner's active record
//!   count below it. Candidates are evaluated least-salient-first so the floor
//!   protects exactly the memories worth keeping.
//!
//! Forgetting is a soft delete (`state = 'forgotten'`): the audit trail
//! survives, recall excludes the row. Decision logic is pure
//! ([`forgetting_decision`], [`effective_half_life_days`]); the runner
//! ([`run_forgetting`]) scans, decides, applies.

use serde::{Deserialize, Serialize};

use super::{
    age_in_days, clamp01, now_rfc3339, shift_days, storage_error, JobResult, MemoryRecord,
    Substrate,
};

/// The scan window: the pass asks the substrate for candidates older than
/// `now - SCAN_HALF_LIVES * half_life_days`, generously past any half-life a
/// salience extension could produce.
pub const SCAN_HALF_LIVES: f64 = 3.0;

/// How many candidates one pass considers at most.
pub const FORGETTING_SCAN_LIMIT: usize = 256;

/// The forgetting policy: half-life and its salience lever, plus the retention
/// floor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ForgettingPolicy {
    /// The base half-life in days for a zero-salience, un-recalled record.
    #[serde(default = "default_half_life_days")]
    pub half_life_days: f64,
    /// How strongly salience extends the half-life: the multiplier is
    /// `1 + salience_extension * salience`. `1.0` (the default) means a
    /// maximally salient record lives twice as long.
    #[serde(default = "default_salience_extension")]
    pub salience_extension: f64,
    /// The retention floor: never drop the owner's active record count below
    /// this, no matter how stale the candidates are.
    #[serde(default = "default_min_keep")]
    pub min_keep: usize,
    /// The reinforcement window in days the substrate counts traces over
    /// (informational for the runner's candidate scan; the substrate enforces
    /// its own window).
    #[serde(default = "default_reinforcement_window_days")]
    pub reinforcement_window_days: u32,
}

fn default_half_life_days() -> f64 {
    30.0
}

fn default_salience_extension() -> f64 {
    1.0
}

fn default_min_keep() -> usize {
    10
}

fn default_reinforcement_window_days() -> u32 {
    30
}

impl Default for ForgettingPolicy {
    fn default() -> Self {
        Self {
            half_life_days: default_half_life_days(),
            salience_extension: default_salience_extension(),
            min_keep: default_min_keep(),
            reinforcement_window_days: default_reinforcement_window_days(),
        }
    }
}

/// What the decision says to do with one candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgettingAction {
    /// Un-recalled past the salience-extended half-life: soft-delete it.
    Forget,
    /// Either reinforced, or still inside its half-life: keep it, refresh its
    /// decay anchor.
    KeepAndRefresh,
}

/// The decision plus whether the keeper's anchor should move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgettingDecision {
    /// The action to take.
    pub action: ForgettingAction,
    /// Whether to [`SubstrateApi::touch`] the record (true for keeps: a
    /// refreshed anchor is what keeps it).
    pub refresh: bool,
}

/// The half-life one record effectively gets, in days:
/// `half_life_days * (1 + salience_extension * salience)`, with non-finite or
/// negative policy values treated as their neutral equivalents (a negative
/// extension is clamped to zero — salience never shortens a memory).
pub fn effective_half_life_days(policy: &ForgettingPolicy, salience: f64) -> f64 {
    let base = if policy.half_life_days.is_finite() && policy.half_life_days > 0.0 {
        policy.half_life_days
    } else {
        // A non-positive half-life is meaningless; the neutral fallback is the
        // policy default's job. Use the crate default so a bad config cannot
        // mass-forget.
        ForgettingPolicy::default().half_life_days
    };
    let extension = if policy.salience_extension.is_finite() {
        policy.salience_extension.max(0.0)
    } else {
        0.0
    };
    base * (1.0 + extension * clamp01(salience))
}

/// The pure decision for one candidate: `now` is RFC3339; `reinforcement` is
/// the record's trace count inside the window.
///
/// Reinforced records always keep (and refresh). Un-recalled records forget
/// once their age passes the salience-extended half-life. An unparseable
/// timestamp yields age 0 — the record keeps (lenient, like [`crate::decay`]).
pub fn forgetting_decision(
    policy: &ForgettingPolicy,
    record: &MemoryRecord,
    now: &str,
    reinforcement: u32,
) -> ForgettingDecision {
    if reinforcement > 0 {
        return ForgettingDecision {
            action: ForgettingAction::KeepAndRefresh,
            refresh: true,
        };
    }
    let age = age_in_days(record.created_at.as_str(), now);
    let half_life = effective_half_life_days(policy, record.salience);
    if age > half_life {
        ForgettingDecision {
            action: ForgettingAction::Forget,
            refresh: false,
        }
    } else {
        ForgettingDecision {
            action: ForgettingAction::KeepAndRefresh,
            refresh: true,
        }
    }
}

/// What one forgetting pass did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForgettingReport {
    /// Candidates the pass evaluated.
    #[serde(default)]
    pub candidates: usize,
    /// Records soft-deleted (`state = 'forgotten'`).
    #[serde(default)]
    pub forgotten: usize,
    /// The forgotten records' ids.
    #[serde(default)]
    pub forgotten_ids: Vec<String>,
    /// Records kept and anchor-refreshed.
    #[serde(default)]
    pub kept: usize,
    /// Candidates skipped to honor `min_keep`.
    #[serde(default)]
    pub min_keep_protected: usize,
}

/// Run one forgetting pass over an owner's memory.
///
/// The scan: the substrate's stale listing, un-recalled rows only
/// (`min_reinforcement = 1` — its semantics are "reinforcement below this"),
/// older than a generous multiple of the half-life. Candidates are evaluated
/// least-salient-first so the `min_keep` floor protects the most salient
/// memories. Reinforced records that still surface (for instance when the
/// substrate's window differs from the policy's) keep and refresh rather than
/// forget — the decision function is authoritative.
pub async fn run_forgetting(
    substrate: &Substrate,
    owner: &str,
    policy: &ForgettingPolicy,
) -> JobResult<ForgettingReport> {
    let now = now_rfc3339();
    let scan_days = (SCAN_HALF_LIVES * effective_half_life_days(policy, 1.0))
        .ceil()
        .max(1.0) as i64;
    let cutoff = shift_days(&now, -scan_days);

    let mut candidates = substrate
        .stale(owner, &cutoff, 1, FORGETTING_SCAN_LIMIT)
        .await
        .map_err(|error| storage_error(format!("forgetter: stale scan: {error}")))?;
    retain_active_candidates(&mut candidates);

    let mut report = ForgettingReport {
        candidates: candidates.len(),
        ..ForgettingReport::default()
    };

    // The active count the min_keep floor protects (workspace-unfiltered: the
    // policy is the owner's, not one workspace's).
    let mut active_total = substrate
        .active_records(&super::RecordSelector::active(owner, ""))
        .await
        .map_err(|error| storage_error(format!("forgetter: active count: {error}")))?
        .len();

    // Least salient first; ties oldest-first so the pass clears exactly what
    // the curve says to clear first.
    candidates.sort_by(|a, b| {
        let salience = a
            .salience
            .partial_cmp(&b.salience)
            .unwrap_or(std::cmp::Ordering::Equal);
        if salience.is_eq() {
            b.created_at.cmp(&a.created_at)
        } else {
            salience
        }
    });

    for (index, record) in candidates.iter().enumerate() {
        let reinforcement = substrate
            .reinforcement(&record.id, policy.reinforcement_window_days)
            .await
            .unwrap_or(0);
        let decision = forgetting_decision(policy, record, &now, reinforcement);
        match decision.action {
            ForgettingAction::Forget => {
                // The floor: stop at the first forget that would breach it —
                // every later candidate is at least as salient, so none of
                // them may go either.
                if active_total.saturating_sub(1) < policy.min_keep {
                    report.min_keep_protected += candidates.len() - index;
                    break;
                }
                let forgotten = substrate
                    .forget(&record.id)
                    .await
                    .map_err(|error| storage_error(format!("forgetter: forgetting: {error}")))?;
                if forgotten {
                    report.forgotten += 1;
                    report.forgotten_ids.push(record.id.clone());
                    active_total = active_total.saturating_sub(1);
                }
            }
            ForgettingAction::KeepAndRefresh => {
                if decision.refresh {
                    let _ = substrate.touch(&record.id).await;
                }
                report.kept += 1;
            }
        }
    }

    Ok(report)
}

/// Keep the candidate list honest: drop anything the substrate listed that is
/// not active (defensive — the substrate's own scan filters, but the pass
/// never forgets a superseded row by accident).
fn retain_active_candidates(candidates: &mut Vec<MemoryRecord>) {
    candidates.retain(|record| record.state == super::states::ACTIVE);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;

    const NOW: &str = "2026-03-01T00:00:00+00:00";

    fn record_created_days_ago(id: &str, days: i64, salience: f64) -> MemoryRecord {
        let created = shift_days(NOW, -days);
        let mut record = MemoryRecord {
            id: id.to_string(),
            memory_type: "semantic".to_string(),
            content: format!("record {id}"),
            summary: None,
            pillar: "experiential".to_string(),
            category: "knowledge".to_string(),
            about: Some("topic".to_string()),
            confidence: 0.6,
            trust: 0.5,
            salience,
            asserted_at: created.clone(),
            valid_from: created.clone(),
            valid_until: None,
            supersedes: None,
            state: "active".to_string(),
            workspace: "test".to_string(),
            project: "test".to_string(),
            created_at: created,
            embedding: None,
            trigger_when: None,
            success_count: 0,
            fail_count: 0,
        };
        // Keep the mock's own workspace stamp consistent.
        record.workspace = "test".to_string();
        record
    }

    #[test]
    fn unreinforced_past_half_life_is_forgotten() {
        let policy = ForgettingPolicy::default();
        let record = record_created_days_ago("old", 90, 0.0);
        let decision = forgetting_decision(&policy, &record, NOW, 0);
        assert_eq!(decision.action, ForgettingAction::Forget);
    }

    #[test]
    fn reinforced_records_keep_and_refresh() {
        let policy = ForgettingPolicy::default();
        let record = record_created_days_ago("used", 365, 0.0);
        let decision = forgetting_decision(&policy, &record, NOW, 2);
        assert_eq!(decision.action, ForgettingAction::KeepAndRefresh);
        assert!(decision.refresh);
    }

    #[test]
    fn salience_extends_the_half_life() {
        let policy = ForgettingPolicy::default();
        // Flat record, 40 days old, half-life 30: gone.
        let flat = record_created_days_ago("flat", 40, 0.0);
        assert_eq!(
            forgetting_decision(&policy, &flat, NOW, 0).action,
            ForgettingAction::Forget
        );
        // Same age, maximal salience: half-life 60, still inside it.
        let vivid = record_created_days_ago("vivid", 40, 1.0);
        assert!((effective_half_life_days(&policy, 1.0) - 60.0).abs() < 1e-9);
        assert_eq!(
            forgetting_decision(&policy, &vivid, NOW, 0).action,
            ForgettingAction::KeepAndRefresh
        );
        // The W2.3 gate: the vivid record outlives the equally old flat one.
    }

    #[test]
    fn degenerate_policies_never_mass_forget() {
        let policy = ForgettingPolicy {
            half_life_days: 0.0,
            ..ForgettingPolicy::default()
        };
        let record = record_created_days_ago("young", 1, 0.0);
        // A zero half-life is nonsense; the neutral default protects the row.
        assert_eq!(
            forgetting_decision(&policy, &record, NOW, 0).action,
            ForgettingAction::KeepAndRefresh
        );
        let nan_policy = ForgettingPolicy {
            salience_extension: f64::NAN,
            ..ForgettingPolicy::default()
        };
        // NaN extension behaves like no extension.
        assert!(
            (effective_half_life_days(&nan_policy, 1.0) - policy.half_life_days.max(30.0)).abs()
                < 1e-9
        );
    }

    #[tokio::test]
    async fn the_pass_forgets_the_stale_and_keeps_the_fresh() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            // The candidates are real active rows (the active count and the
            // stale scan must agree).
            let ancient = record_created_days_ago("ancient_flat", 120, 0.0);
            let recent = record_created_days_ago("recent", 5, 0.0);
            state.records.push(ancient.clone());
            state.records.push(recent.clone());
            state
                .records
                .push(record_created_days_ago("anchor", 1, 0.0));
            state.stale_rows = vec![ancient, recent];
            state.reinforcement_counts.insert("recent".to_string(), 3);
        }
        let substrate: Substrate = mock.clone();
        let policy = ForgettingPolicy {
            min_keep: 0,
            ..ForgettingPolicy::default()
        };
        let report = run_forgetting(&substrate, "owner-a", &policy)
            .await
            .unwrap();

        assert_eq!(report.candidates, 2);
        assert_eq!(report.forgotten, 1);
        assert_eq!(report.forgotten_ids, vec!["ancient_flat".to_string()]);
        assert_eq!(report.kept, 1, "the reinforced row keeps");

        let state = mock.lock();
        assert_eq!(state.state_of("ancient_flat").as_deref(), Some("forgotten"));
        assert_eq!(state.state_of("recent").as_deref(), Some("active"));
        assert!(state.calls.iter().any(|call| *call == "touch:recent"));
    }

    #[tokio::test]
    async fn min_keep_protects_the_most_salient_survivors() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            // Three stale candidates, one unrelated active record: 4 active total.
            state.stale_rows = vec![
                record_created_days_ago("stale_low", 120, 0.0),
                record_created_days_ago("stale_mid", 120, 0.4),
                record_created_days_ago("stale_high", 120, 0.9),
            ];
            state.records.push(record_created_days_ago("fresh", 1, 0.5));
            state
                .records
                .push(record_created_days_ago("stale_low", 120, 0.0));
            state
                .records
                .push(record_created_days_ago("stale_mid", 120, 0.4));
            state
                .records
                .push(record_created_days_ago("stale_high", 120, 0.9));
        }
        let substrate: Substrate = mock.clone();
        let policy = ForgettingPolicy {
            min_keep: 3,
            ..ForgettingPolicy::default()
        };
        let report = run_forgetting(&substrate, "owner-a", &policy)
            .await
            .unwrap();

        // Active count 4, floor 3: exactly one forget, the least salient one.
        assert_eq!(report.forgotten, 1);
        assert_eq!(report.forgotten_ids, vec!["stale_low".to_string()]);
        assert_eq!(report.min_keep_protected, 2);

        let state = mock.lock();
        assert_eq!(state.state_of("stale_low").as_deref(), Some("forgotten"));
        assert_eq!(state.state_of("stale_mid").as_deref(), Some("active"));
        assert_eq!(state.state_of("stale_high").as_deref(), Some("active"));
    }
}
