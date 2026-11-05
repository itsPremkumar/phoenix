//! Evidence: the audit trail every proactive artifact carries.
//!
//! A proactive claim without evidence is a guess wearing a badge. Every card,
//! insight and anomaly this engine produces carries an [`EvidenceTrail`]: the
//! signals, watches, predictions and operator facts it was derived from, each
//! with a weight. The trail is what makes a proactive decision auditable after
//! the fact — and what the eval harness replays.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most evidence one artifact carries. The oldest entries fall off first,
/// because a decision's recent support matters more than its ancient history.
pub const MAX_EVIDENCE: usize = 32;

/// One piece of evidence behind a proactive decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    /// Where the evidence came from: `signal`, `watch`, `insight`, `prediction`,
    /// `anomaly`, `routine`, `goal` or `operator`.
    pub source: String,
    /// The stable reference of the object: a signal signature, a rule id, an
    /// insight id.
    pub reference: String,
    /// A one-line account a human can read without context.
    pub note: String,
    /// How much this item supports the decision, 0..=1.
    pub weight: f64,
    /// When it was recorded.
    pub recorded_at: String,
}

impl EvidenceItem {
    /// A new evidence item, stamped now, weight clamped into 0..=1.
    pub fn new(
        source: impl Into<String>,
        reference: impl Into<String>,
        note: impl Into<String>,
        weight: f64,
    ) -> Self {
        EvidenceItem {
            source: source.into(),
            reference: reference.into(),
            note: note.into(),
            weight: weight.clamp(0.0, 1.0),
            recorded_at: chrono::Utc::now().to_rfc3339(),
        }
    }
}

/// The ordered trail of evidence behind one proactive artifact.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EvidenceTrail {
    items: Vec<EvidenceItem>,
}

impl EvidenceTrail {
    /// An empty trail.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one item, dropping the oldest past the cap.
    pub fn push(&mut self, item: EvidenceItem) {
        if self.items.len() >= MAX_EVIDENCE {
            self.items.remove(0);
        }
        self.items.push(item);
    }

    /// The items, oldest first.
    pub fn items(&self) -> &[EvidenceItem] {
        &self.items
    }

    /// How many items the trail carries.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether nothing supports the artifact at all.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The combined support of the trail, 0..=1, by noisy-or combination.
    ///
    /// Noisy-or means adding evidence can never lower the combined support,
    /// which is the property an audit trail needs: the account of why grows,
    /// it never shrinks.
    pub fn combined(&self) -> f64 {
        let failure = self
            .items()
            .iter()
            .map(|item| 1.0 - item.weight.clamp(0.0, 1.0))
            .product::<f64>();
        1.0 - failure
    }

    /// The trail as JSON for storage and the API.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_clamp_and_combine_by_noisy_or() {
        let mut trail = EvidenceTrail::new();
        trail.push(EvidenceItem::new(
            "signal",
            "run-failed:a",
            "the run failed",
            0.5,
        ));
        trail.push(EvidenceItem::new(
            "watch",
            "system-runs-failing",
            "watch fired",
            2.0,
        ));
        trail.push(EvidenceItem::new(
            "operator",
            "mandate-1",
            "operator said so",
            -1.0,
        ));
        let weights: Vec<f64> = trail.items().iter().map(|item| item.weight).collect();
        assert_eq!(weights, vec![0.5, 1.0, 0.0]);
        // Noisy-or of 0.5 and 1.0 is exactly 1.0, and the 0.0 item adds nothing.
        assert!((trail.combined() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn adding_evidence_never_lowers_combined_support() {
        let mut trail = EvidenceTrail::new();
        trail.push(EvidenceItem::new("signal", "s1", "one", 0.3));
        let first = trail.combined();
        trail.push(EvidenceItem::new("prediction", "p1", "two", 0.4));
        assert!(trail.combined() >= first);
    }

    #[test]
    fn the_trail_is_capped_and_drops_oldest() {
        let mut trail = EvidenceTrail::new();
        for i in 0..(MAX_EVIDENCE + 5) {
            trail.push(EvidenceItem::new("signal", format!("s{i}"), "n", 0.1));
        }
        assert_eq!(trail.len(), MAX_EVIDENCE);
        assert_eq!(trail.items().first().unwrap().reference, "s5");
        assert_eq!(trail.items().last().unwrap().reference, "s36");
    }

    #[test]
    fn json_round_trip() {
        let mut trail = EvidenceTrail::new();
        trail.push(EvidenceItem::new("signal", "s1", "one", 0.4));
        let restored: EvidenceTrail =
            serde_json::from_value(trail.to_json()).expect("trail serializes");
        assert_eq!(restored, trail);
    }
}
