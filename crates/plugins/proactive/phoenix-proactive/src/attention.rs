//! The attention model: the cost side of every interruption decision.
//!
//! Horvitz's mixed-initiative principle: act when the expected value of acting
//! exceeds the cost of the interruption. The engine's utility side lives in
//! arbitration; this module owns the cost side — where the user's attention is,
//! how deep their focus is, and how much of the attention budget they have
//! already lent the agent today.
//!
//! The host reports the state; the engine never guesses it. A wrong guess about
//! attention is exactly the failure that makes proactive agents feel invasive.

use serde::{Deserialize, Serialize};

/// Where the user's attention is right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionState {
    /// Working with the agent right now: cards land immediately, nearly free.
    Engaged,
    /// Around, but busy elsewhere.
    #[default]
    Available,
    /// Away from the desk: everything waits for return or the next brief.
    Away,
    /// Explicit do-not-disturb. Only urgent severity breaks through, at cost.
    DoNotDisturb,
}

impl AttentionState {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            AttentionState::Engaged => "engaged",
            AttentionState::Available => "available",
            AttentionState::Away => "away",
            AttentionState::DoNotDisturb => "do_not_disturb",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<AttentionState> {
        match value {
            "engaged" => Some(AttentionState::Engaged),
            "available" => Some(AttentionState::Available),
            "away" => Some(AttentionState::Away),
            "do_not_disturb" => Some(AttentionState::DoNotDisturb),
            _ => None,
        }
    }

    /// The base interruption cost of this state, 0..=1.
    pub fn interruption_cost(self) -> f64 {
        match self {
            AttentionState::Engaged => 0.05,
            AttentionState::Available => 0.20,
            AttentionState::Away => 0.70,
            AttentionState::DoNotDisturb => 0.90,
        }
    }
}

/// The day's attention ledger: how many interruptions were spent, against what
/// budget. It rolls over at local midnight and is the gate's hard arithmetic —
/// attention is budgeted like money because it is scarcer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttentionLedger {
    /// The local date the counts belong to, `YYYY-MM-DD`.
    pub date: String,
    /// Cards delivered today that consumed attention.
    pub interruptions_today: u32,
    /// The daily allowance the operator granted.
    pub budget: u32,
    /// When the last attention-consuming card went out.
    pub last_interruption_at: Option<String>,
}

impl AttentionLedger {
    /// A fresh ledger for today with the given budget.
    pub fn new(budget: u32, now_local: chrono::DateTime<chrono::Local>) -> Self {
        AttentionLedger {
            date: now_local.date_naive().to_string(),
            interruptions_today: 0,
            budget,
            last_interruption_at: None,
        }
    }

    /// Roll the ledger at local midnight.
    pub fn roll(&mut self, now_local: chrono::DateTime<chrono::Local>) {
        let today = now_local.date_naive().to_string();
        if self.date != today {
            self.date = today;
            self.interruptions_today = 0;
        }
    }

    /// How much budget is left today.
    pub fn budget_left(&self) -> u32 {
        self.budget.saturating_sub(self.interruptions_today)
    }

    /// Record one attention-consuming delivery.
    pub fn record_interruption(&mut self, now: chrono::DateTime<chrono::Utc>) {
        self.interruptions_today = self.interruptions_today.saturating_add(1);
        self.last_interruption_at = Some(now.to_rfc3339());
    }

    /// The cost multiplier from budget pressure: 1.0 with a full budget, rising
    /// to 2.5 once the budget is spent. A zero budget multiplies hard — the
    /// operator asked for quiet and quiet is what multiplication enforces.
    pub fn budget_pressure_multiplier(&self) -> f64 {
        if self.budget == 0 {
            return 2.5;
        }
        let used = f64::from(self.interruptions_today) / f64::from(self.budget);
        1.0 + used.clamp(0.0, 1.5)
    }
}

/// The attention context one tick is judged under.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AttentionContext {
    /// The reported state.
    pub state: AttentionState,
    /// How deep in focused work the user is per host telemetry, 0..=1. A value
    /// of 0 means "unknown" and adds no cost.
    pub focus_depth: f64,
}

impl Default for AttentionContext {
    fn default() -> Self {
        AttentionContext {
            state: AttentionState::Available,
            focus_depth: 0.0,
        }
    }
}

impl AttentionContext {
    /// The interruption cost of a card of the given severity under this
    /// context, 0..=1.
    ///
    /// Urgent severity carries a discount: real emergencies are cheaper to
    /// interrupt with, because the alternative cost of silence is higher. The
    /// discount never reaches zero — even urgent news costs something.
    pub fn cost(&self, severity: crate::signal::Severity) -> f64 {
        let base = self.state.interruption_cost();
        let focus = self.focus_depth.clamp(0.0, 1.0) * 0.5;
        let discount = match severity {
            crate::signal::Severity::Urgent => 0.35,
            crate::signal::Severity::Notable | crate::signal::Severity::Info => 0.0,
        };
        (base + focus - discount).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::Severity;
    use chrono::TimeZone;

    fn ctx(state: AttentionState) -> AttentionContext {
        AttentionContext {
            state,
            focus_depth: 0.0,
        }
    }

    #[test]
    fn state_costs_order() {
        assert!(
            ctx(AttentionState::Engaged).cost(Severity::Notable)
                < ctx(AttentionState::Available).cost(Severity::Notable)
        );
        assert!(
            ctx(AttentionState::Available).cost(Severity::Notable)
                < ctx(AttentionState::Away).cost(Severity::Notable)
        );
        assert!(
            ctx(AttentionState::Away).cost(Severity::Notable)
                < ctx(AttentionState::DoNotDisturb).cost(Severity::Notable)
        );
    }

    #[test]
    fn urgent_is_cheaper_to_deliver_but_never_free() {
        let dnd = ctx(AttentionState::DoNotDisturb);
        let urgent = dnd.cost(Severity::Urgent);
        let notable = dnd.cost(Severity::Notable);
        assert!(urgent < notable);
        assert!(urgent > 0.0);
    }

    #[test]
    fn focus_depth_raises_cost() {
        let shallow = AttentionContext {
            state: AttentionState::Available,
            focus_depth: 0.0,
        };
        let deep = AttentionContext {
            state: AttentionState::Available,
            focus_depth: 1.0,
        };
        assert!(deep.cost(Severity::Notable) > shallow.cost(Severity::Notable));
    }

    #[test]
    fn ledger_rolls_at_local_midnight() {
        let morning = chrono::Local
            .with_ymd_and_hms(2026, 11, 2, 9, 0, 0)
            .single()
            .unwrap();
        let mut ledger = AttentionLedger::new(4, morning);
        ledger.interruptions_today = 3;
        let next_day = chrono::Local
            .with_ymd_and_hms(2026, 11, 3, 0, 30, 0)
            .single()
            .unwrap();
        ledger.roll(next_day);
        assert_eq!(ledger.interruptions_today, 0);
        assert_eq!(ledger.budget_left(), 4);
    }

    #[test]
    fn budget_pressure_monotonically_rises() {
        let morning = chrono::Local
            .with_ymd_and_hms(2026, 11, 2, 9, 0, 0)
            .single()
            .unwrap();
        let mut ledger = AttentionLedger::new(4, morning);
        let fresh = ledger.budget_pressure_multiplier();
        ledger.record_interruption(chrono::Utc::now());
        let after_one = ledger.budget_pressure_multiplier();
        ledger.interruptions_today = 10;
        let spent = ledger.budget_pressure_multiplier();
        assert!(fresh < after_one && after_one < spent);
        assert!(spent <= 2.5 + 1e-9);
    }

    #[test]
    fn zero_budget_pressures_hard() {
        let morning = chrono::Local
            .with_ymd_and_hms(2026, 11, 2, 9, 0, 0)
            .single()
            .unwrap();
        let ledger = AttentionLedger::new(0, morning);
        assert!((ledger.budget_pressure_multiplier() - 2.5).abs() < 1e-9);
    }

    #[test]
    fn state_parses_round_trip() {
        assert_eq!(
            AttentionState::parse("do_not_disturb"),
            Some(AttentionState::DoNotDisturb)
        );
        assert_eq!(AttentionState::parse("busy"), None);
    }
}
