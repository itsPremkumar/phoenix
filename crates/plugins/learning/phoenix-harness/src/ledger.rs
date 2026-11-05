//! Budget accounting: `R = k + 3k·probes` rollouts and `P = 3k` improvement stages.
//!
//! The base executions count toward each mode. Retries are separate invocation counts;
//! selection and reflection are recorded outside this ledger, because they are not part of
//! the improvement procedure. At the paper's default of one probe per harness the identity
//! is the published `R = 4k, P = 3k`; more probes replicate each candidate and each final to
//! separate a good edit from a lucky rollout.

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};

/// `R = k + 3k·probes`: `k` shared base + `2k·probes` candidate rollouts + `k·probes`
/// final rollouts. At `probes = 1` this is the published `R = 4k`.
pub fn expected_rollouts(k: usize) -> usize {
    expected_rollouts_with_probes(k, 1)
}

/// The generalised rollout budget for a run with `probes` replicates per harness.
pub fn expected_rollouts_with_probes(k: usize, probes: usize) -> usize {
    k + 3 * k * probes.max(1)
}

/// `P = 3k`: `k` INV + `k` DOM + `k` compositions. Replicates do not add sessions.
pub fn expected_sessions(k: usize) -> usize {
    3 * k
}

/// One recorded event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `rollout` or `session`.
    pub kind: String,
    /// The label the event is known by.
    pub label: String,
    /// What it cost.
    pub usd: f64,
    /// Whether it was served from the audit cache.
    pub cached: bool,
    /// How many invocations it took.
    pub attempts: usize,
}

/// Everything one mode spent on one task, recorded as it happens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ledger {
    /// The recursion mode.
    pub mode: String,
    /// The task.
    pub task_id: String,
    /// The width or depth of the recursion.
    pub k: usize,
    /// How many replicates each candidate and final is rolled.
    pub probes: usize,
    /// The recorded events, in order.
    pub entries: Vec<Entry>,
}

impl Ledger {
    /// A fresh ledger at the published budget (one probe per harness).
    pub fn new(mode: impl Into<String>, task_id: impl Into<String>, k: usize) -> Self {
        Self {
            mode: mode.into(),
            task_id: task_id.into(),
            k,
            probes: 1,
            entries: Vec::new(),
        }
    }

    /// Set the replicate count the identity is checked against.
    pub fn with_probes(mut self, probes: usize) -> Self {
        self.probes = probes.max(1);
        self
    }

    /// Record a rollout.
    pub fn rollout(&mut self, label: impl Into<String>, usd: f64, cached: bool) {
        self.entries.push(Entry {
            kind: "rollout".to_string(),
            label: label.into(),
            usd,
            cached,
            attempts: 1,
        });
    }

    /// Record an improvement session.
    pub fn session(&mut self, label: impl Into<String>, usd: f64, cached: bool, attempts: usize) {
        self.entries.push(Entry {
            kind: "session".to_string(),
            label: label.into(),
            usd,
            cached,
            attempts,
        });
    }

    /// The number of rollouts recorded.
    pub fn r(&self) -> usize {
        self.count("rollout")
    }

    /// The number of improvement sessions recorded.
    pub fn p(&self) -> usize {
        self.count("session")
    }

    fn count(&self, kind: &str) -> usize {
        self.entries.iter().filter(|e| e.kind == kind).count()
    }

    /// Everything the run cost.
    pub fn usd(&self) -> f64 {
        round6(self.entries.iter().map(|e| e.usd).sum())
    }

    /// What the rollouts cost.
    pub fn rollout_usd(&self) -> f64 {
        round6(
            self.entries
                .iter()
                .filter(|e| e.kind == "rollout")
                .map(|e| e.usd)
                .sum(),
        )
    }

    /// What the improvement sessions cost.
    pub fn session_usd(&self) -> f64 {
        round6(
            self.entries
                .iter()
                .filter(|e| e.kind == "session")
                .map(|e| e.usd)
                .sum(),
        )
    }

    /// The labels of the events of one kind.
    pub fn labels(&self, kind: &str) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.label.clone())
            .collect()
    }

    /// The number of invocations the sessions took, retries included.
    pub fn session_attempts(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind == "session")
            .map(|e| e.attempts)
            .sum()
    }

    /// Refuse to close unless the recorded events show exactly `R = k + 3k·probes` and
    /// `P = 3k`, with no duplicate label.
    ///
    /// Duplicates are checked before the counts, because a duplicate can satisfy them: a
    /// repeated label means two stages wrote the same run id and one silently overwrote the
    /// other, so a candidate the ledger counts was never actually produced.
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

    /// The ledger as a record.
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
        // R = k + 3k·probes: one base, two candidates and one final, each probed twice.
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
        // Drop one rollout, not one session: the counts are checked separately.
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
