//! The sensitivity model: what the user's decisions teach the gate.
//!
//! The loop is the one THUNLP's ProactiveAgent measured and Claude Duet promises:
//! an **accept** says "more like this", a **reject** says "not this", and an
//! **ignore** — the most honest signal of all — says "I was busy, and you guessed
//! wrong about that". Ignoring raises the effective cooldown for the kind, so a
//! user who never answers runs-failed cards sees fewer of them without anyone
//! having to configure anything.
//!
//! The model is deliberately conservative: fewer than `MIN_OBSERVATIONS` decisions
//! for a kind changes nothing. An agent that rewrites its manners after two
//! data points is not learning, it is flailing.

use crate::signal::SignalKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How many decisions of one kind must exist before they move the gate.
pub const MIN_OBSERVATIONS: u32 = 5;

/// A decision the user made about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackDecision {
    /// The user took the proposal.
    Accept,
    /// The user said no.
    Reject,
    /// The user dismissed it without deciding.
    Ignore,
    /// The user pushed it back to later.
    Snooze,
}

impl FeedbackDecision {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            FeedbackDecision::Accept => "accept",
            FeedbackDecision::Reject => "reject",
            FeedbackDecision::Ignore => "ignore",
            FeedbackDecision::Snooze => "snooze",
        }
    }

    /// Parse the wire name, refusing everything else.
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

/// The counts one signal kind has accumulated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindStats {
    /// How many cards were accepted.
    pub accepted: u32,
    /// How many cards were rejected.
    pub rejected: u32,
    /// How many cards were ignored.
    pub ignored: u32,
    /// How many cards were snoozed.
    pub snoozed: u32,
    /// Whether the operator muted the kind outright.
    #[serde(default)]
    pub muted: bool,
}

impl KindStats {
    /// The total number of decisions recorded.
    pub fn total(&self) -> u32 {
        self.accepted + self.rejected + self.ignored + self.snoozed
    }

    /// The share of decisions that were accepts, 0..=1, 0 when there are none.
    pub fn accept_ratio(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            f64::from(self.accepted) / f64::from(total)
        }
    }

    /// The probability the user accepts a card of this kind, used by
    /// arbitration's expected-value scoring. Thin data keeps the neutral 0.5
    /// prior; learned data is clamped away from certainty in both directions,
    /// because no kind is ever certain.
    pub fn accept_probability(&self) -> f64 {
        if self.total() < MIN_OBSERVATIONS {
            return 0.5;
        }
        self.accept_ratio().clamp(0.05, 0.95)
    }

    /// The share of decisions that were ignores, 0..=1, 0 when there are none.
    pub fn ignore_ratio(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            f64::from(self.ignored) / f64::from(total)
        }
    }
}

/// What the gate has learned, per signal kind.
///
/// The model serializes to one JSON value that lives in the proactive state table,
/// so it survives a restart and can be inspected by the operator.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SensitivityModel {
    /// Per-kind statistics, keyed by the kind's wire name.
    pub kinds: HashMap<String, KindStats>,
}

impl SensitivityModel {
    /// Record one decision.
    pub fn record(&mut self, kind: SignalKind, decision: FeedbackDecision) {
        let stats = self.kinds.entry(kind.as_str().to_string()).or_default();
        match decision {
            FeedbackDecision::Accept => stats.accepted += 1,
            FeedbackDecision::Reject => stats.rejected += 1,
            FeedbackDecision::Ignore => stats.ignored += 1,
            FeedbackDecision::Snooze => stats.snoozed += 1,
        }
    }

    /// Whether the operator muted the kind.
    pub fn is_muted(&self, kind: SignalKind) -> bool {
        self.kinds
            .get(kind.as_str())
            .map(|stats| stats.muted)
            .unwrap_or(false)
    }

    /// Mute or unmute a kind. Muting is an operator decision; the model only
    /// ever reads it.
    pub fn set_muted(&mut self, kind: SignalKind, muted: bool) {
        self.kinds
            .entry(kind.as_str().to_string())
            .or_default()
            .muted = muted;
    }

    /// Whether enough ignores have accumulated that this kind should speak less.
    ///
    /// "Less" is a deferral at the gate, not a drop: the signal still reaches the
    /// brief. The bar is high — a strong majority of ignores *and* almost no
    /// accepts — because a user who ignores everything is not asking for silence,
    /// they are asking for the agent to pick its moments.
    pub fn wants_less(&self, kind: SignalKind) -> bool {
        let Some(stats) = self.kinds.get(kind.as_str()) else {
            return false;
        };
        stats.total() >= MIN_OBSERVATIONS
            && stats.ignore_ratio() > 0.6
            && stats.accept_ratio() < 0.2
    }

    /// The multiplier applied to the configured minimum gap for this kind.
    ///
    /// 1.0 until the observations are there; then it grows with the ignore ratio,
    /// so a kind that is always ignored waits roughly twice as long between cards.
    pub fn cooldown_multiplier(&self, kind: SignalKind) -> f64 {
        let Some(stats) = self.kinds.get(kind.as_str()) else {
            return 1.0;
        };
        if stats.total() < MIN_OBSERVATIONS {
            return 1.0;
        }
        1.0 + stats.ignore_ratio()
    }

    /// The trust weight for this kind, 0.5..=2.0, used by judgment to order cards
    /// and by autonomous mode to budget its daily allowance.
    ///
    /// A kind whose accepts dominate earns weight; a kind whose rejects dominate
    /// loses it. Thin data weighs nothing.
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

    /// The probability the user accepts this kind, per
    /// [`KindStats::accept_probability`], with the 0.5 prior for unseen kinds.
    pub fn accept_probability(&self, kind: SignalKind) -> f64 {
        self.kinds
            .get(kind.as_str())
            .map(|stats| stats.accept_probability())
            .unwrap_or(0.5)
    }

    /// Serialize for the state table.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Restore from the state table. A value that does not parse is the default —
    /// the model restarts its learning rather than refusing to start.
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
