use crate::signal::SignalKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MIN_OBSERVATIONS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackDecision {
    Accept,
    Reject,
    Ignore,
    Snooze,
}

impl FeedbackDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            FeedbackDecision::Accept => "accept",
            FeedbackDecision::Reject => "reject",
            FeedbackDecision::Ignore => "ignore",
            FeedbackDecision::Snooze => "snooze",
        }
    }

    pub fn parse(value: &str) -> Option<FeedbackDecision> {
        match value {
            "accept" => Some(FeedbackDecision::Accept),
            "reject" => Some(FeedbackDecision::Reject),
            "ignore" => Some(FeedbackDecision::Ignore),
            "snooze" => Some(FeedbackDecision::Snooze),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindStats {
    pub accepted: u32,
    pub rejected: u32,
    pub ignored: u32,
    pub snoozed: u32,
    #[serde(default)]
    pub muted: bool,
}

impl KindStats {
    pub fn total(&self) -> u32 {
        self.accepted + self.rejected + self.ignored + self.snoozed
    }

    pub fn accept_ratio(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            f64::from(self.accepted) / f64::from(total)
        }
    }

    pub fn accept_probability(&self) -> f64 {
        if self.total() < MIN_OBSERVATIONS {
            return 0.5;
        }
        self.accept_ratio().clamp(0.05, 0.95)
    }

    pub fn ignore_ratio(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            f64::from(self.ignored) / f64::from(total)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SensitivityModel {
    pub kinds: HashMap<String, KindStats>,
}

impl SensitivityModel {
    pub fn record(&mut self, kind: SignalKind, decision: FeedbackDecision) {
        let stats = self.kinds.entry(kind.as_str().to_string()).or_default();
        match decision {
            FeedbackDecision::Accept => stats.accepted += 1,
            FeedbackDecision::Reject => stats.rejected += 1,
            FeedbackDecision::Ignore => stats.ignored += 1,
            FeedbackDecision::Snooze => stats.snoozed += 1,
        }
    }

    pub fn is_muted(&self, kind: SignalKind) -> bool {
        self.kinds
            .get(kind.as_str())
            .map(|stats| stats.muted)
            .unwrap_or(false)
    }

    pub fn set_muted(&mut self, kind: SignalKind, muted: bool) {
        self.kinds
            .entry(kind.as_str().to_string())
            .or_default()
            .muted = muted;
    }

    pub fn wants_less(&self, kind: SignalKind) -> bool {
        let Some(stats) = self.kinds.get(kind.as_str()) else {
            return false;
        };
        stats.total() >= MIN_OBSERVATIONS
            && stats.ignore_ratio() > 0.6
            && stats.accept_ratio() < 0.2
    }

    pub fn cooldown_multiplier(&self, kind: SignalKind) -> f64 {
        let Some(stats) = self.kinds.get(kind.as_str()) else {
            return 1.0;
        };
        if stats.total() < MIN_OBSERVATIONS {
            return 1.0;
        }
        1.0 + stats.ignore_ratio()
    }

    pub fn weight(&self, kind: SignalKind) -> f64 {
        let Some(stats) = self.kinds.get(kind.as_str()) else {
            return 1.0;
        };
        if stats.total() < MIN_OBSERVATIONS {
            return 1.0;
        }
        let weight = 1.0 + 0.5 * stats.accept_ratio()
            - 0.4 * stats.ignore_ratio()
            - 0.2 * (f64::from(stats.rejected) / f64::from(stats.total()));
        weight.clamp(0.5, 2.0)
    }

    pub fn accept_probability(&self, kind: SignalKind) -> f64 {
        self.kinds
            .get(kind.as_str())
            .map(|stats| stats.accept_probability())
            .unwrap_or(0.5)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    pub fn from_json(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_data_changes_nothing() {
        let mut model = SensitivityModel::default();
        for _ in 0..(MIN_OBSERVATIONS - 1) {
            model.record(SignalKind::RunFailed, FeedbackDecision::Ignore);
        }
        assert!(!model.wants_less(SignalKind::RunFailed));
        assert_eq!(model.cooldown_multiplier(SignalKind::RunFailed), 1.0);
        assert_eq!(model.weight(SignalKind::RunFailed), 1.0);
    }

    #[test]
    fn ignores_grow_the_cooldown_and_defer() {
        let mut model = SensitivityModel::default();
        for _ in 0..8 {
            model.record(SignalKind::ToolErrorSpike, FeedbackDecision::Ignore);
        }
        assert!(model.wants_less(SignalKind::ToolErrorSpike));
        assert!(model.cooldown_multiplier(SignalKind::ToolErrorSpike) > 1.5);
        assert!(model.weight(SignalKind::ToolErrorSpike) < 1.0);
    }

    #[test]
    fn accepts_raise_the_weight() {
        let mut model = SensitivityModel::default();
        for _ in 0..8 {
            model.record(SignalKind::RunFailed, FeedbackDecision::Accept);
        }
        assert!(!model.wants_less(SignalKind::RunFailed));
        assert!(model.weight(SignalKind::RunFailed) > 1.2);
    }

    #[test]
    fn mute_is_explicit_and_obeyed() {
        let mut model = SensitivityModel::default();
        assert!(!model.is_muted(SignalKind::RunCompleted));
        model.set_muted(SignalKind::RunCompleted, true);
        assert!(model.is_muted(SignalKind::RunCompleted));
    }

    #[test]
    fn serializes_round_trip() {
        let mut model = SensitivityModel::default();
        model.record(SignalKind::RunFailed, FeedbackDecision::Accept);
        model.set_muted(SignalKind::RunCompleted, true);
        let restored = SensitivityModel::from_json(model.to_json());
        assert_eq!(
            restored.kinds.get("run_failed").map(|stats| stats.accepted),
            Some(1)
        );
        assert!(restored.is_muted(SignalKind::RunCompleted));
    }

    #[test]
    fn junk_json_is_the_default() {
        let restored = SensitivityModel::from_json(serde_json::json!("not a model"));
        assert!(restored.kinds.is_empty());
    }
}
