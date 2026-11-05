//! Routine mining: recurring rhythms become offered automations.
//!
//! A user who exports the same report every Friday, or whose nightly sync fails
//! every third day, has a routine. Routines are the highest-value proactive
//! offer there is — "want me to do this for you?" — and the cheapest to detect:
//! no model, just intervals. A signature that recurs at least
//! [`MIN_OCCURRENCES`] times with a regular cadence (low interval variance) is a
//! [`RoutineCandidate`], which the engine turns into a create-automation
//! proposal card. Detection only ever proposes; it never schedules anything by
//! itself.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The fewest occurrences before a rhythm counts as a routine.
pub const MIN_OCCURRENCES: usize = 3;

/// A candidate routine: one signature's observed rhythm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineCandidate {
    /// The recurring thing, by signature.
    pub signature: String,
    /// The kind it belongs to.
    pub kind: String,
    /// How many occurrences were seen in the window.
    pub occurrences: usize,
    /// The mean interval between occurrences, in hours.
    pub mean_interval_hours: f64,
    /// Regularity 0..=1: `1 - cv`, the complement of the coefficient of
    /// variation of the intervals. 1.0 is clockwork.
    pub regularity: f64,
    /// A one-line account for a card.
    pub statement: String,
}

impl RoutineCandidate {
    /// Whether this candidate is confident enough to offer as an automation.
    pub fn is_offerable(&self) -> bool {
        self.occurrences >= MIN_OCCURRENCES
            && self.regularity >= OFFER_REGULARITY
            && self.mean_interval_hours.is_finite()
            && self.mean_interval_hours > 0.0
    }

    /// A human card title for the offer.
    pub fn offer_title(&self) -> String {
        format!(
            "`{}` recurs every ~{:.0}h — automate it?",
            self.signature, self.mean_interval_hours
        )
    }
}

/// The regularity a candidate needs before the engine offers to automate it.
pub const OFFER_REGULARITY: f64 = 0.65;

/// The miner: per-signature occurrence history, pruned to a rolling window.
#[derive(Debug, Clone, Default)]
pub struct RoutineMiner {
    history: std::collections::HashMap<String, (String, Vec<DateTime<Utc>>)>,
    window_days: i64,
}

impl RoutineMiner {
    /// A miner that remembers `window_days` of history per signature.
    pub fn new(window_days: i64) -> Self {
        RoutineMiner {
            history: std::collections::HashMap::new(),
            window_days: window_days.max(1),
        }
    }

    /// Fold in one occurrence of a signature.
    pub fn observe(&mut self, signature: &str, kind: &str, at: DateTime<Utc>) {
        let entry = self
            .history
            .entry(signature.to_string())
            .or_insert_with(|| (kind.to_string(), Vec::new()));
        entry.0 = kind.to_string();
        entry.1.push(at);
        entry.1.sort();
        let cutoff = at - chrono::Duration::days(self.window_days);
        entry.1.retain(|time| *time >= cutoff);
    }

    /// Mine every tracked signature for rhythms worth offering.
    pub fn mine(&self) -> Vec<RoutineCandidate> {
        let mut candidates: Vec<RoutineCandidate> = self
            .history
            .iter()
            .filter_map(|(signature, (kind, times))| {
                let intervals: Vec<f64> = times
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).num_minutes() as f64 / 60.0)
                    .collect();
                if times.len() < MIN_OCCURRENCES || intervals.is_empty() {
                    return None;
                }
                let mean = intervals.iter().sum::<f64>() / intervals.len() as f64;
                if mean <= 0.0 || !mean.is_finite() {
                    return None;
                }
                let variance = intervals
                    .iter()
                    .map(|interval| (interval - mean).powi(2))
                    .sum::<f64>()
                    / intervals.len() as f64;
                let cv = variance.sqrt() / mean;
                let regularity = (1.0 - cv).clamp(0.0, 1.0);
                let candidate = RoutineCandidate {
                    signature: signature.clone(),
                    kind: kind.clone(),
                    occurrences: times.len(),
                    mean_interval_hours: mean,
                    regularity,
                    statement: format!(
                        "`{signature}` has occurred {} times, about every {mean:.1}h (regularity {regularity:.2}).",
                        times.len()
                    ),
                };
                if candidate.is_offerable() {
                    Some(candidate)
                } else {
                    None
                }
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.regularity
                .partial_cmp(&a.regularity)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates
    }

    /// The signatures currently tracked.
    pub fn tracked(&self) -> usize {
        self.history.len()
    }

    /// Forget one signature — for muted offers.
    pub fn forget(&mut self, signature: &str) {
        self.history.remove(signature);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 1, hour, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn clockwork_recurrence_is_mined() {
        let mut miner = RoutineMiner::new(30);
        // Every 24 hours, sharp, four times.
        for day in 0..4u32 {
            miner.observe(
                "nightly-sync",
                "run_completed",
                at(0) + chrono::Duration::hours(24 * day as i64),
            );
        }
        let candidates = miner.mine();
        assert_eq!(candidates.len(), 1);
        let candidate = &candidates[0];
        assert_eq!(candidate.signature, "nightly-sync");
        assert!((candidate.mean_interval_hours - 24.0).abs() < 1e-9);
        assert!((candidate.regularity - 1.0).abs() < 1e-9);
        assert!(candidate.is_offerable());
        assert!(candidate.offer_title().contains("24h"));
    }

    #[test]
    fn irregular_noise_is_not_a_routine() {
        let mut miner = RoutineMiner::new(30);
        miner.observe("noise", "custom", at(1));
        miner.observe("noise", "custom", at(2));
        miner.observe("noise", "custom", at(3));
        miner.observe("noise", "custom", at(23));
        assert!(miner.mine().is_empty());
    }

    #[test]
    fn too_few_occurrences_stay_silent() {
        let mut miner = RoutineMiner::new(30);
        miner.observe("twice", "run_failed", at(1));
        miner.observe("twice", "run_failed", at(2));
        assert!(miner.mine().is_empty());
    }

    #[test]
    fn history_is_pruned_to_the_window() {
        let mut miner = RoutineMiner::new(2);
        let old = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();
        miner.observe("old", "custom", old);
        miner.observe("old", "custom", old + chrono::Duration::hours(1));
        miner.observe("old", "custom", old + chrono::Duration::hours(2));
        miner.observe(
            "old",
            "custom",
            Utc.with_ymd_and_hms(2026, 11, 1, 0, 0, 0).single().unwrap(),
        );
        // The three old occurrences fell outside the 2-day window.
        assert!(miner.mine().is_empty());
    }

    #[test]
    fn forget_silences_a_signature() {
        let mut miner = RoutineMiner::new(30);
        for day in 0..4u32 {
            miner.observe(
                "nightly-sync",
                "run_completed",
                at(0) + chrono::Duration::hours(24 * day as i64),
            );
        }
        miner.forget("nightly-sync");
        assert!(miner.mine().is_empty());
        assert_eq!(miner.tracked(), 0);
    }
}
