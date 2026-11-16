use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const MIN_OCCURRENCES: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineCandidate {
    pub signature: String,
    pub kind: String,
    pub occurrences: usize,
    pub mean_interval_hours: f64,
    pub regularity: f64,
    pub statement: String,
}

impl RoutineCandidate {
    pub fn is_offerable(&self) -> bool {
        self.occurrences >= MIN_OCCURRENCES
            && self.regularity >= OFFER_REGULARITY
            && self.mean_interval_hours.is_finite()
            && self.mean_interval_hours > 0.0
    }

    pub fn offer_title(&self) -> String {
        format!(
            "`{}` recurs every ~{:.0}h — automate it?",
            self.signature, self.mean_interval_hours
        )
    }
}

pub const OFFER_REGULARITY: f64 = 0.65;

#[derive(Debug, Clone, Default)]
pub struct RoutineMiner {
    history: std::collections::HashMap<String, (String, Vec<DateTime<Utc>>)>,
    window_days: i64,
}

impl RoutineMiner {
    pub fn new(window_days: i64) -> Self {
        RoutineMiner {
            history: std::collections::HashMap::new(),
            window_days: window_days.max(1),
        }
    }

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

    pub fn tracked(&self) -> usize {
        self.history.len()
    }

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
