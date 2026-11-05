//! The offline replay harness: score the proactive loop without a live user.
//!
//! ProactiveBench's four-outcome vocabulary is the right confusion matrix for
//! any proactive system, because the cells are not symmetric in cost: a
//! **false alarm** spends the user's attention (the scarcest resource), a
//! **missed need** loses the user's time, and a **non-response** is free. The
//! harness replays labeled cases through the real gate and the real judge —
//! not a mock — and reports precision, recall, F1 and the false-alarm rate,
//! so a policy or sensitivity change can be A/B'd in CI before it ever
//! interrupts anybody.

use serde::{Deserialize, Serialize};

use crate::feedback::SensitivityModel;
use crate::judgment::{HeuristicJudge, Verdict};
use crate::policy::{GateOutcome, GatePolicy, ProactiveConfig};
use crate::signal::Signal;

/// Whether the user, truthfully, needed help at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// Help was needed; interrupting would have been right.
    Needed,
    /// Help was not needed; staying silent would have been right.
    NotNeeded,
}

/// What the engine actually did with the case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// A card was emitted.
    Interrupted,
    /// Nothing was shown.
    Silent,
}

/// One of the four outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The engine interrupted and help was needed.
    CorrectDetection,
    /// The engine interrupted and help was not needed — the costly cell.
    FalseAlarm,
    /// The engine stayed silent and help was needed — the lost cell.
    MissedNeed,
    /// The engine stayed silent and nothing was needed — the free cell.
    NonResponse,
}

/// Classify one replay step.
pub fn classify(action: Action, label: Label) -> Outcome {
    match (action, label) {
        (Action::Interrupted, Label::Needed) => Outcome::CorrectDetection,
        (Action::Interrupted, Label::NotNeeded) => Outcome::FalseAlarm,
        (Action::Silent, Label::Needed) => Outcome::MissedNeed,
        (Action::Silent, Label::NotNeeded) => Outcome::NonResponse,
    }
}

/// One replay case: a signal, what the engine did, and the truth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayCase {
    /// The signal that arrived.
    pub signal: Signal,
    /// Whether the user truly needed help then.
    pub label: Label,
}

/// The aggregate report over a replay run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayReport {
    pub correct_detections: u32,
    pub false_alarms: u32,
    pub missed_needs: u32,
    pub non_responses: u32,
}

impl ReplayReport {
    /// Record one outcome.
    pub fn record(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::CorrectDetection => self.correct_detections += 1,
            Outcome::FalseAlarm => self.false_alarms += 1,
            Outcome::MissedNeed => self.missed_needs += 1,
            Outcome::NonResponse => self.non_responses += 1,
        }
    }

    /// The total cases replayed.
    pub fn total(&self) -> u32 {
        self.correct_detections + self.false_alarms + self.missed_needs + self.non_responses
    }

    /// Precision over interruptions: of the cards shown, the share that were
    /// wanted. Zero when nothing was shown.
    pub fn precision(&self) -> f64 {
        let interrupted = self.correct_detections + self.false_alarms;
        if interrupted == 0 {
            0.0
        } else {
            f64::from(self.correct_detections) / f64::from(interrupted)
        }
    }

    /// Recall over needs: of the moments help was needed, the share a card
    /// appeared for.
    pub fn recall(&self) -> f64 {
        let needed = self.correct_detections + self.missed_needs;
        if needed == 0 {
            0.0
        } else {
            f64::from(self.correct_detections) / f64::from(needed)
        }
    }

    /// The false-alarm rate: of the moments nothing was needed, the share a
    /// card appeared for anyway. The number the gate exists to push down.
    pub fn false_alarm_rate(&self) -> f64 {
        let not_needed = self.false_alarms + self.non_responses;
        if not_needed == 0 {
            0.0
        } else {
            f64::from(self.false_alarms) / f64::from(not_needed)
        }
    }

    /// F1 over precision and recall, 0 when both are 0.
    pub fn f1(&self) -> f64 {
        let precision = self.precision();
        let recall = self.recall();
        if precision + recall == 0.0 {
            0.0
        } else {
            2.0 * precision * recall / (precision + recall)
        }
    }

    /// Accuracy over all four cells.
    pub fn accuracy(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            f64::from(self.correct_detections + self.non_responses) / f64::from(total)
        }
    }

    /// Whether this report dominates another: at least as few false alarms and
    /// at least as many correct detections. Used by config sweeps.
    pub fn dominates(&self, other: &ReplayReport) -> bool {
        self.false_alarms <= other.false_alarms
            && self.correct_detections >= other.correct_detections
            && (self.false_alarms, self.correct_detections)
                != (other.false_alarms, other.correct_detections)
    }
}

/// Replay labeled cases through the real gate and the real heuristic judge.
///
/// A case counts as `Interrupted` when the gate admits the signal and judgment
/// says `Suggest`, `Ask` or `Act` — a note or an ignore is silence, matching
/// the engine's delivery semantics. The same `now`, ledger state and pending
/// signatures are passed for every case: the harness scores the *policy and
/// judgment*, not the ledger bookkeeping.
pub fn replay(
    cases: &[ReplayCase],
    config: &ProactiveConfig,
    sensitivity: &SensitivityModel,
    now: chrono::DateTime<chrono::Local>,
) -> ReplayReport {
    let gate = GatePolicy::new(config, sensitivity, false);
    let mut report = ReplayReport::default();
    for case in cases {
        let interrupted = match gate.decide(&case.signal, now, 0, None, &[], &[]).outcome {
            GateOutcome::Admit => {
                let judgment = HeuristicJudge::judge(&case.signal, sensitivity, 0);
                matches!(
                    judgment.verdict,
                    Verdict::Suggest | Verdict::Ask | Verdict::Act
                )
            }
            _ => false,
        };
        let action = if interrupted {
            Action::Interrupted
        } else {
            Action::Silent
        };
        report.record(classify(action, case.label));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{Severity, SignalKind};
    use chrono::TimeZone;

    fn case(kind: SignalKind, severity: Severity, signature: &str, label: Label) -> ReplayCase {
        let mut signal = Signal::new(kind, signature, "something happened");
        signal.severity = severity;
        ReplayCase { signal, label }
    }

    fn daytime() -> chrono::DateTime<chrono::Local> {
        chrono::Local
            .with_ymd_and_hms(2026, 11, 2, 14, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn classification_is_the_confusion_matrix() {
        assert_eq!(
            classify(Action::Interrupted, Label::Needed),
            Outcome::CorrectDetection
        );
        assert_eq!(
            classify(Action::Interrupted, Label::NotNeeded),
            Outcome::FalseAlarm
        );
        assert_eq!(classify(Action::Silent, Label::Needed), Outcome::MissedNeed);
        assert_eq!(
            classify(Action::Silent, Label::NotNeeded),
            Outcome::NonResponse
        );
    }

    #[test]
    fn a_clean_gate_run_alarms_on_needs_and_stays_quiet_on_noise() {
        let cases = vec![
            case(
                SignalKind::RunFailed,
                Severity::Notable,
                "run-failed:a",
                Label::Needed,
            ),
            case(
                SignalKind::RunFailed,
                Severity::Notable,
                "run-failed:b",
                Label::Needed,
            ),
            case(
                SignalKind::RunCompleted,
                Severity::Info,
                "run-done:a",
                Label::NotNeeded,
            ),
            case(
                SignalKind::RunCompleted,
                Severity::Info,
                "run-done:b",
                Label::NotNeeded,
            ),
        ];
        let report = replay(
            &cases,
            &ProactiveConfig::default(),
            &SensitivityModel::default(),
            daytime(),
        );
        assert_eq!(report.correct_detections, 2);
        assert_eq!(report.non_responses, 2);
        assert_eq!(report.false_alarms, 0);
        assert_eq!(report.missed_needs, 0);
        assert!((report.precision() - 1.0).abs() < 1e-9);
        assert!((report.recall() - 1.0).abs() < 1e-9);
        assert!((report.f1() - 1.0).abs() < 1e-9);
        assert!((report.false_alarm_rate() - 0.0).abs() < 1e-9);
        assert!((report.accuracy() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn an_always_interrupting_gate_has_a_perfect_recall_and_a_terrible_false_alarm_rate() {
        let cases: Vec<ReplayCase> = (0..10)
            .map(|i| {
                case(
                    SignalKind::RunFailed,
                    Severity::Notable,
                    &format!("unique-{i}"),
                    if i < 5 {
                        Label::Needed
                    } else {
                        Label::NotNeeded
                    },
                )
            })
            .collect();
        let report = replay(
            &cases,
            &ProactiveConfig::default(),
            &SensitivityModel::default(),
            daytime(),
        );
        assert_eq!(report.correct_detections, 5);
        assert_eq!(report.false_alarms, 5);
        assert!((report.recall() - 1.0).abs() < 1e-9);
        // Every not-needed moment was alarmed: the false-alarm rate over the
        // not-needed moments is 1.0, the worst the gate can do.
        assert!((report.false_alarm_rate() - 1.0).abs() < 1e-9);
        assert!((report.precision() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_silent_gate_misses_everything_and_costs_nothing() {
        let cases: Vec<ReplayCase> = (0..4)
            .map(|i| {
                case(
                    SignalKind::RunCompleted,
                    Severity::Info,
                    &format!("quiet-{i}"),
                    Label::Needed,
                )
            })
            .collect();
        let report = replay(
            &cases,
            &ProactiveConfig::default(),
            &SensitivityModel::default(),
            daytime(),
        );
        assert_eq!(report.missed_needs, 4);
        assert!((report.recall() - 0.0).abs() < 1e-9);
        assert!((report.f1() - 0.0).abs() < 1e-9);
    }

    #[test]
    fn dominance_prefers_fewer_false_alarms_at_equal_detection() {
        let better = ReplayReport {
            correct_detections: 5,
            false_alarms: 1,
            missed_needs: 0,
            non_responses: 9,
        };
        let worse = ReplayReport {
            correct_detections: 5,
            false_alarms: 3,
            missed_needs: 0,
            non_responses: 7,
        };
        assert!(better.dominates(&worse));
        assert!(!worse.dominates(&better));
        assert!(!better.dominates(&better));
    }

    #[test]
    fn reports_serialize_for_the_api() {
        let report = ReplayReport {
            correct_detections: 3,
            false_alarms: 1,
            missed_needs: 1,
            non_responses: 3,
        };
        let json = serde_json::to_string(&report).unwrap();
        let restored: ReplayReport = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, report);
        assert_eq!(restored.total(), 8);
    }
}
