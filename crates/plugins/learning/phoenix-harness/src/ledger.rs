use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};

pub fn expected_rollouts(k: usize) -> usize {
    expected_rollouts_with_probes(k, 1)
}

pub fn expected_rollouts_with_probes(k: usize, probes: usize) -> usize {
    k + 3 * k * probes.max(1)
}

pub fn expected_sessions(k: usize) -> usize {
    3 * k
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: String,
    pub label: String,
    pub usd: f64,
    pub cached: bool,
    pub attempts: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ledger {
    pub mode: String,
    pub task_id: String,
    pub k: usize,
    pub probes: usize,
    pub entries: Vec<Entry>,
}

impl Ledger {
    pub fn new(mode: impl Into<String>, task_id: impl Into<String>, k: usize) -> Self {
        Self {
            mode: mode.into(),
            task_id: task_id.into(),
            k,
            probes: 1,
            entries: Vec::new(),
        }
    }

    pub fn with_probes(mut self, probes: usize) -> Self {
        self.probes = probes.max(1);
        self
    }

    pub fn rollout(&mut self, label: impl Into<String>, usd: f64, cached: bool) {
        self.entries.push(Entry {
            kind: "rollout".to_string(),
            label: label.into(),
            usd,
            cached,
            attempts: 1,
        });
    }

    pub fn session(&mut self, label: impl Into<String>, usd: f64, cached: bool, attempts: usize) {
        self.entries.push(Entry {
            kind: "session".to_string(),
            label: label.into(),
            usd,
            cached,
            attempts,
        });
    }

    pub fn r(&self) -> usize {
        self.count("rollout")
    }

    pub fn p(&self) -> usize {
        self.count("session")
    }

    fn count(&self, kind: &str) -> usize {
        self.entries.iter().filter(|e| e.kind == kind).count()
    }

    pub fn usd(&self) -> f64 {
        round6(self.entries.iter().map(|e| e.usd).sum())
    }

    pub fn rollout_usd(&self) -> f64 {
        round6(
            self.entries
                .iter()
                .filter(|e| e.kind == "rollout")
                .map(|e| e.usd)
                .sum(),
        )
    }

    pub fn session_usd(&self) -> f64 {
        round6(
            self.entries
                .iter()
                .filter(|e| e.kind == "session")
                .map(|e| e.usd)
                .sum(),
        )
    }

    pub fn labels(&self, kind: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.label.clone())
            .collect()
    }

    pub fn session_attempts(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == "session")
            .map(|e| e.attempts)
            .sum()
    }

    pub fn assert_identity(&self) -> Result<()> {
        let want_r = expected_rollouts_with_probes(self.k, self.probes);
        let want_p = expected_sessions(self.k);
        let rollouts = self.labels("rollout");
        let sessions = self.labels("session");
        let mut duplicates: Vec<String> = Vec::new();
        for list in [&rollouts, &sessions] {
            for label in list {
                if list.iter().filter(|other| *other == label).count() > 1
                    && !duplicates.contains(label)
                {
                    duplicates.push(label.clone());
                }
            }
        }
        duplicates.sort();
        if duplicates.is_empty() && self.r() == want_r && self.p() == want_p {
            return Ok(());
        }
        let mut detail = vec![
            format!(
                "{}-{} {}: R={} (want {want_r}), P={} (want {want_p})",
                self.mode,
                self.k,
                self.task_id,
                self.r(),
                self.p()
            ),
            format!("  rollouts: {}", join_or_none(&rollouts)),
            format!("  sessions: {}", join_or_none(&sessions)),
        ];
        if !duplicates.is_empty() {
            detail.push(format!(
                "  DUPLICATE labels: {duplicates:?} -- a repeated label means two stages wrote \
                 the same run id and one silently overwrote the other, so a candidate the ledger \
                 counts was never actually produced"
            ));
        }
        Err(HarnessError::Budget(detail.join("\n")))
    }

    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode,
            "task_id": self.task_id,
            "k": self.k,
            "probes": self.probes,
            "R": self.r(),
            "expected_R": expected_rollouts_with_probes(self.k, self.probes),
            "P": self.p(),
            "expected_P": expected_sessions(self.k),
            "session_attempts": self.session_attempts(),
            "usd": self.usd(),
            "rollout_usd": self.rollout_usd(),
            "session_usd": self.session_usd(),
            "rollouts": self.labels("rollout"),
            "sessions": self.labels("session"),
        })
    }
}

fn join_or_none(labels: &[String]) -> String {
    if labels.is_empty() {
        "(none)".to_string()
    } else {
        labels.join(", ")
    }
}

fn round6(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed_ledger(k: usize) -> Ledger {
        let mut ledger = Ledger::new("agg", "task-1", k);
        for index in 1..=k {
            ledger.rollout(format!("base{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.rollout(format!("inv{index}"), 0.0, false);
            ledger.rollout(format!("dom{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.rollout(format!("agg{index}"), 0.0, false);
        }
        for index in 1..=k {
            ledger.session(format!("inv{index}"), 0.0, false, 1);
            ledger.session(format!("dom{index}"), 0.0, false, 1);
            ledger.session(format!("agg{index}"), 0.0, false, 1);
        }
        ledger
    }

    #[test]
    fn a_closed_ledger_passes() {
        closed_ledger(2).assert_identity().unwrap();
        assert_eq!(expected_rollouts(2), 8);
        assert_eq!(expected_sessions(2), 6);
    }

    #[test]
    fn the_identity_generalises_with_probes() {
        let mut ledger = Ledger::new("agg", "task-1", 1).with_probes(2);
        ledger.rollout("base1", 0.0, false);
        for probe in 1..=2 {
            ledger.rollout(format!("inv1#{probe}"), 0.0, false);
            ledger.rollout(format!("dom1#{probe}"), 0.0, false);
            ledger.rollout(format!("agg1#{probe}"), 0.0, false);
        }
        ledger.session("inv1", 0.0, false, 1);
        ledger.session("dom1", 0.0, false, 1);
        ledger.session("agg1", 0.0, false, 1);
        ledger.assert_identity().unwrap();
        assert_eq!(expected_rollouts_with_probes(1, 2), 7);
        assert_eq!(expected_rollouts_with_probes(2, 1), 8);
        assert_eq!(
            expected_rollouts_with_probes(3, 0),
            4 * 3,
            "probes floors at 1"
        );
    }

    #[test]
    fn a_short_ledger_fails() {
        let mut ledger = closed_ledger(2);
        let index = ledger
            .entries
            .iter()
            .rposition(|entry| entry.kind == "rollout")
            .expect("a rollout");
        ledger.entries.remove(index);
        let error = ledger.assert_identity().unwrap_err();
        assert!(error.to_string().contains("R=7 (want 8)"), "{error}");
    }

    #[test]
    fn a_duplicate_label_fails_even_when_the_counts_match() {
        let mut ledger = closed_ledger(1);
        ledger.rollout("agg1", 0.0, false);
        let error = ledger.assert_identity().unwrap_err();
        assert!(error.to_string().contains("DUPLICATE"));
    }
}
