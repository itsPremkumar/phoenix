//! The trust ladder: autonomy is earned per signal kind, never granted in bulk.
//!
//! The operator mandate sets the ceiling; the ladder decides where under that
//! ceiling each kind stands. A kind climbs only on the evidence of the user's
//! own decisions — a run of accepts with almost no rejects — and it falls at
//! the first real rejection of a card it acted on. Every rung change is a
//! recorded event with its reason, because silent autonomy drift is how
//! proactive agents lose their operator's trust in the first place.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::feedback::{FeedbackDecision, SensitivityModel};
use crate::mandate::AutonomyLevel;
use crate::signal::SignalKind;

/// How many decisions a kind needs before the ladder moves it off the floor.
pub const MIN_DECISIONS_FOR_PROMOTION: u32 = 8;

/// The accept ratio at or above which a kind is trusted to rise.
pub const PROMOTION_ACCEPT_RATIO: f64 = 0.8;

/// The hard floor of the ladder: observe, inform, recommend — never more,
/// however well a kind is loved.
pub const LADDER_FLOOR: AutonomyLevel = AutonomyLevel::L2Recommend;

/// The hard ceiling the ladder itself may reach, mandate aside. Level 5
/// (workflow mandates) is never earned by feedback; it is only ever granted
/// explicitly by an operator.
pub const LADDER_CEILING: AutonomyLevel = AutonomyLevel::L4BoundedExecute;

/// One rung change, recorded so the operator can audit how authority moved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrustEvent {
    /// The signal kind the rung moved for.
    pub kind: String,
    /// The level before.
    pub from: AutonomyLevel,
    /// The level after.
    pub to: AutonomyLevel,
    /// Why the rung moved.
    pub reason: String,
    /// When it moved.
    pub at: String,
}

/// The per-kind autonomy ladder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrustLadder {
    levels: HashMap<String, AutonomyLevel>,
    #[serde(default)]
    events: Vec<TrustEvent>,
}

impl TrustLadder {
    /// The level a kind currently stands at: the learned rung, clamped by the
    /// operator's mandate ceiling. Kinds the ladder has no data for start at
    /// the floor.
    pub fn level_for(&self, kind: SignalKind, mandate_ceiling: AutonomyLevel) -> AutonomyLevel {
        let learned = self
            .levels
            .get(kind.as_str())
            .copied()
            .unwrap_or(LADDER_FLOOR);
        learned.min(mandate_ceiling).max(LADDER_FLOOR)
    }

    /// Re-evaluate one kind against the sensitivity model and move its rung if
    /// the evidence justifies it. Returns the recorded event, if any.
    ///
    /// Promotion needs `MIN_DECISIONS_FOR_PROMOTION` decisions with an accept
    /// ratio of at least `PROMOTION_ACCEPT_RATIO` and no rejects at the level
    /// being left. Demotion happens on any reject of an executed action.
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
        let next = if stats.rejected > 0 && current > LADDER_FLOOR {
            // A rejection at this rung steps the kind back down one rung, no
            // matter how good its accept ratio is. Trust falls faster than it
            // rises; that asymmetry is the point.
            AutonomyLevel::from_level(current as u8 - 1)
        } else if stats.accept_ratio() >= PROMOTION_ACCEPT_RATIO && stats.rejected == 0 {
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
                "promoted: {} accepts / {} decisions, no rejects",
                stats.accepted,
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

    /// Record a demotion caused by an explicit operator decision — the fastest
    /// way a kind loses a rung.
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

    /// The recorded rung changes, most recent last.
    pub fn events(&self) -> &[TrustEvent] {
        &self.events
    }

    /// The raw learned rungs, for the API and persistence.
    pub fn levels(&self) -> &HashMap<String, AutonomyLevel> {
        &self.levels
    }

    /// The ladder as JSON for persistence.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Restore from JSON; junk is an empty ladder — everyone starts at the floor.
    pub fn from_json(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }
}

impl AutonomyLevel {
    /// The level from its ordinal, saturating at the defined range. Used by the
    /// ladder's one-rung arithmetic.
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
        // Again from L3: the ceiling of earned trust is L4.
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
        // Promotion is capped at L4 even with a perfect record.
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

        // One reject steps back down.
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
