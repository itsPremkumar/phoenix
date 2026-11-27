use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::feedback::{FeedbackDecision, SensitivityModel};
use crate::mandate::AutonomyLevel;
use crate::signal::SignalKind;

pub const MIN_DECISIONS_FOR_PROMOTION: u32 = 8;

pub const PROMOTION_ACCEPT_RATIO: f64 = 0.8;

pub const LADDER_FLOOR: AutonomyLevel = AutonomyLevel::L2Recommend;

pub const LADDER_CEILING: AutonomyLevel = AutonomyLevel::L4BoundedExecute;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrustEvent {
    pub kind: String,
    pub from: AutonomyLevel,
    pub to: AutonomyLevel,
    pub reason: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrustLadder {
    levels: HashMap<String, AutonomyLevel>,
    #[serde(default)]
    events: Vec<TrustEvent>,
    /// Last observed cumulative reject count per kind. Used to tell a *new*
    /// reject from a historical one: sensitivity counters never decay, so
    /// without this a single reject demoted the ladder on every later accept.
    #[serde(default)]
    last_rejected: HashMap<String, u32>,
    /// Accepted count at the last observed reject; a kind must earn this many
    /// fresh accepts again before it can be promoted back.
    #[serde(default)]
    accepted_at_last_reject: HashMap<String, u32>,
}

impl TrustLadder {
    pub fn level_for(&self, kind: SignalKind, mandate_ceiling: AutonomyLevel) -> AutonomyLevel {
        let learned = self
            .levels
            .get(kind.as_str())
            .copied()
            .unwrap_or(LADDER_FLOOR);
        learned.min(mandate_ceiling).max(LADDER_FLOOR)
    }

    pub fn reevaluate(
        &mut self,
        kind: SignalKind,
        sensitivity: &SensitivityModel,
        mandate_ceiling: AutonomyLevel,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<TrustEvent> {
        let current = self.level_for(kind, mandate_ceiling);
        let stats = sensitivity.kinds.get(kind.as_str())?;
        if stats.total() < MIN_DECISIONS_FOR_PROMOTION {
            return None;
        }
        let key = kind.as_str().to_string();
        let prior_rejected = self.last_rejected.get(&key).copied().unwrap_or(0);
        let new_reject = stats.rejected > prior_rejected;
        self.last_rejected.insert(key.clone(), stats.rejected);
        if new_reject {
            self.accepted_at_last_reject
                .insert(key.clone(), stats.accepted);
        }
        let clean_accepts = stats
            .accepted
            .saturating_sub(self.accepted_at_last_reject.get(&key).copied().unwrap_or(0));
        let next = if new_reject && current > LADDER_FLOOR {
            // A fresh reject costs exactly one rung. Historical rejects must
            // not keep firing on every subsequent decision.
            AutonomyLevel::from_level(current as u8 - 1)
        } else if stats.accept_ratio() >= PROMOTION_ACCEPT_RATIO
            && clean_accepts >= MIN_DECISIONS_FOR_PROMOTION
        {
            // A kind with old rejects can earn its way back with a fresh
            // streak of clean accepts instead of being stuck at the floor.
            AutonomyLevel::from_level((current as u8 + 1).min(LADDER_CEILING as u8))
        } else {
            return None;
        };
        let next = next.min(mandate_ceiling).max(LADDER_FLOOR);
        if next == current {
            return None;
        }
        let reason = if next > current {
            format!(
                "promoted: {} clean accepts / {} decisions",
                clean_accepts,
                stats.total()
            )
        } else {
            format!("demoted: {} reject(s) at {}", stats.rejected, current as u8)
        };
        let event = TrustEvent {
            kind: kind.as_str().to_string(),
            from: current,
            to: next,
            reason,
            at: now.to_rfc3339(),
        };
        self.levels.insert(kind.as_str().to_string(), next);
        self.events.push(event.clone());
        if self.events.len() > 100 {
            self.events.remove(0);
        }
        Some(event)
    }

    pub fn demote_to_floor(
        &mut self,
        kind: SignalKind,
        reason: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> TrustEvent {
        let from = self
            .levels
            .get(kind.as_str())
            .copied()
            .unwrap_or(LADDER_FLOOR);
        let event = TrustEvent {
            kind: kind.as_str().to_string(),
            from,
            to: LADDER_FLOOR,
            reason: format!("operator reset: {reason}"),
            at: now.to_rfc3339(),
        };
        self.levels.insert(kind.as_str().to_string(), LADDER_FLOOR);
        self.events.push(event.clone());
        event
    }

    pub fn events(&self) -> &[TrustEvent] {
        &self.events
    }

    pub fn levels(&self) -> &HashMap<String, AutonomyLevel> {
        &self.levels
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    pub fn from_json(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }
}

impl AutonomyLevel {
    pub fn from_level(level: u8) -> AutonomyLevel {
        match level {
            0 => AutonomyLevel::L0Observe,
            1 => AutonomyLevel::L1Inform,
            2 => AutonomyLevel::L2Recommend,
            3 => AutonomyLevel::L3Prepare,
            4 => AutonomyLevel::L4BoundedExecute,
            _ => AutonomyLevel::L5WorkflowMandate,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::KindStats;

    fn sensitivity_with(
        kind: SignalKind,
        accepted: u32,
        rejected: u32,
        ignored: u32,
    ) -> SensitivityModel {
        let mut model = SensitivityModel::default();
        let stats = KindStats {
            accepted,
            rejected,
            ignored,
            snoozed: 0,
            muted: false,
        };
        model.kinds.insert(kind.as_str().to_string(), stats);
        model
    }

    #[test]
    fn kinds_start_at_the_floor() {
        let ladder = TrustLadder::default();
        assert_eq!(
            ladder.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            LADDER_FLOOR
        );
    }

    #[test]
    fn mandate_ceiling_clamps_the_ladder() {
        let mut ladder = TrustLadder::default();
        ladder
            .levels
            .insert("run_failed".to_string(), AutonomyLevel::L4BoundedExecute);
        assert_eq!(
            ladder.level_for(SignalKind::RunFailed, AutonomyLevel::L2Recommend),
            AutonomyLevel::L2Recommend
        );
        assert_eq!(
            ladder.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            AutonomyLevel::L4BoundedExecute
        );
    }

    #[test]
    fn thin_data_never_moves_a_rung() {
        let mut ladder = TrustLadder::default();
        let sensitivity = sensitivity_with(SignalKind::RunFailed, 5, 0, 0);
        assert!(ladder
            .reevaluate(
                SignalKind::RunFailed,
                &sensitivity,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now()
            )
            .is_none());
    }

    #[test]
    fn accepts_promote_one_rung_at_a_time() {
        let mut ladder = TrustLadder::default();
        let sensitivity = sensitivity_with(SignalKind::RunFailed, 10, 0, 0);
        let event = ladder
            .reevaluate(
                SignalKind::RunFailed,
                &sensitivity,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now(),
            )
            .unwrap();
        assert_eq!(event.from, AutonomyLevel::L2Recommend);
        assert_eq!(event.to, AutonomyLevel::L3Prepare);
        let event = ladder
            .reevaluate(
                SignalKind::RunFailed,
                &sensitivity,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now(),
            )
            .unwrap();
        assert_eq!(event.to, AutonomyLevel::L4BoundedExecute);
    }

    #[test]
    fn rejects_demote_and_the_ladder_never_reaches_level_five() {
        let mut ladder = TrustLadder::default();
        ladder
            .levels
            .insert("run_failed".to_string(), AutonomyLevel::L4BoundedExecute);
        let hot = sensitivity_with(SignalKind::RunFailed, 50, 0, 0);
        let event = ladder
            .reevaluate(
                SignalKind::RunFailed,
                &hot,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now(),
            )
            .unwrap_or_else(|| TrustEvent {
                kind: "run_failed".into(),
                from: AutonomyLevel::L4BoundedExecute,
                to: AutonomyLevel::L4BoundedExecute,
                reason: "capped".into(),
                at: String::new(),
            });
        assert_eq!(event.to, AutonomyLevel::L4BoundedExecute);

        let spurned = sensitivity_with(SignalKind::RunFailed, 50, 1, 0);
        let event = ladder
            .reevaluate(
                SignalKind::RunFailed,
                &spurned,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now(),
            )
            .unwrap();
        assert_eq!(event.from, AutonomyLevel::L4BoundedExecute);
        assert_eq!(event.to, AutonomyLevel::L3Prepare);
        assert!(event.reason.contains("demoted"));
    }

    #[test]
    fn one_reject_demotes_once_and_clean_accepts_can_earn_the_rung_back() {
        let mut ladder = TrustLadder::default();
        let mut sensitivity = sensitivity_with(SignalKind::RunFailed, 20, 0, 0);
        assert_eq!(
            ladder
                .reevaluate(
                    SignalKind::RunFailed,
                    &sensitivity,
                    AutonomyLevel::L5WorkflowMandate,
                    chrono::Utc::now()
                )
                .unwrap()
                .to,
            AutonomyLevel::L3Prepare
        );
        assert_eq!(
            ladder
                .reevaluate(
                    SignalKind::RunFailed,
                    &sensitivity,
                    AutonomyLevel::L5WorkflowMandate,
                    chrono::Utc::now()
                )
                .unwrap()
                .to,
            AutonomyLevel::L4BoundedExecute
        );

        // A single newly observed reject costs one rung.
        sensitivity = sensitivity_with(SignalKind::RunFailed, 20, 1, 0);
        let demoted = ladder
            .reevaluate(
                SignalKind::RunFailed,
                &sensitivity,
                AutonomyLevel::L5WorkflowMandate,
                chrono::Utc::now(),
            )
            .unwrap();
        assert_eq!(demoted.to, AutonomyLevel::L3Prepare);

        // The historical reject must not keep demoting on every later decision.
        for _ in 0..5 {
            assert!(ladder
                .reevaluate(
                    SignalKind::RunFailed,
                    &sensitivity,
                    AutonomyLevel::L5WorkflowMandate,
                    chrono::Utc::now(),
                )
                .is_none());
        }
        assert_eq!(
            ladder.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            AutonomyLevel::L3Prepare
        );

        // Eight fresh accepts restore the rung despite the old reject.
        let recovered = sensitivity_with(SignalKind::RunFailed, 28, 1, 0);
        assert_eq!(
            ladder
                .reevaluate(
                    SignalKind::RunFailed,
                    &recovered,
                    AutonomyLevel::L5WorkflowMandate,
                    chrono::Utc::now(),
                )
                .unwrap()
                .to,
            AutonomyLevel::L4BoundedExecute
        );
    }

    #[test]
    fn operator_reset_drops_to_floor_and_is_recorded() {
        let mut ladder = TrustLadder::default();
        ladder
            .levels
            .insert("tool_error_spike".to_string(), AutonomyLevel::L3Prepare);
        let event = ladder.demote_to_floor(
            SignalKind::ToolErrorSpike,
            "acted without asking",
            chrono::Utc::now(),
        );
        assert_eq!(event.to, LADDER_FLOOR);
        assert!(event.reason.contains("operator reset"));
        assert_eq!(ladder.events().len(), 1);
    }

    #[test]
    fn json_round_trip_and_junk_is_empty() {
        let mut ladder = TrustLadder::default();
        ladder
            .levels
            .insert("run_failed".to_string(), AutonomyLevel::L3Prepare);
        let restored = TrustLadder::from_json(ladder.to_json());
        assert_eq!(
            restored.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            AutonomyLevel::L3Prepare
        );
        assert!(TrustLadder::from_json(serde_json::json!(7))
            .levels()
            .is_empty());
    }
}
