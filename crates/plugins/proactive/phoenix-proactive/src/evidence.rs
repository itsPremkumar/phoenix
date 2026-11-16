use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_EVIDENCE: usize = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub source: String,
    pub reference: String,
    pub note: String,
    pub weight: f64,
    pub recorded_at: String,
}

impl EvidenceItem {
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EvidenceTrail {
    items: Vec<EvidenceItem>,
}

impl EvidenceTrail {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, item: EvidenceItem) {
        if self.items.len() >= MAX_EVIDENCE {
            self.items.remove(0);
        }
        self.items.push(item);
    }

    pub fn items(&self) -> &[EvidenceItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn combined(&self) -> f64 {
        let failure = self
            .items()
            .iter()
            .map(|item| 1.0 - item.weight.clamp(0.0, 1.0))
            .product::<f64>();
        1.0 - failure
    }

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
