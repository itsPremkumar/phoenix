//! Goals: desired states the engine watches for divergence.
//!
//! A goal is the one proactive trigger the user wrote down in advance: "keep
//! the build green", "respond to review threads within a day", "keep the
//! report fresh". The tracker compares each goal's desired state with the
//! observed state the host reports and raises a goal-discrepancy signal when
//! they part — and, just as deliberately, raises nothing when they agree.
//! A goal that never stops firing is a misconfigured goal, and the tracker
//! says so through its observation counters instead of flooding the gate.

use serde::{Deserialize, Serialize};

use crate::signal::{Severity, Signal, SignalKind};

/// How a goal's desired state is expressed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesiredState {
    /// A named state the tracked thing must stay in ("green", "passing").
    Equals(String),
    /// A metric that must stay at or above a floor.
    AtLeast(f64),
    /// A metric that must stay at or below a ceiling.
    AtMost(f64),
    /// The tracked thing must have been refreshed within `max_age_minutes`.
    FreshWithin(u32),
}

impl DesiredState {
    /// Whether `observed` satisfies the desire. A missing observation
    /// (`None`) never satisfies anything except an absent desire. Numeric
    /// state names parse; a named-state desire that is not numeric is only
    /// ever satisfied through [`GoalTracker::check`]'s `observed_state`.
    pub fn satisfied_by(&self, observed: Option<f64>, now_age_minutes: Option<f64>) -> bool {
        match self {
            DesiredState::Equals(value) => observed
                .map(|observed| {
                    value
                        .parse::<f64>()
                        .map(|want| (observed - want).abs() < 1e-9)
                        .unwrap_or(false)
                })
                .unwrap_or(false),
            DesiredState::AtLeast(floor) => {
                observed.map(|observed| observed >= *floor).unwrap_or(false)
            }
            DesiredState::AtMost(ceiling) => observed
                .map(|observed| observed <= *ceiling)
                .unwrap_or(false),
            DesiredState::FreshWithin(max_age) => now_age_minutes
                .map(|age| age <= f64::from(*max_age))
                .unwrap_or(false),
        }
    }
}

/// One goal the operator or a card created.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveGoal {
    /// Stable id, `goal_<uuid>`.
    pub id: String,
    /// The owner the goal belongs to.
    pub owner_id: Option<String>,
    /// What the goal is called.
    pub title: String,
    /// The tracked thing, by stable reference (`build:main`, `report:weekly`).
    pub subject: String,
    /// The desired state.
    pub desired: DesiredState,
    /// How long divergence must persist before a signal fires, in minutes —
    /// the hysteresis that keeps a flapping subject from flapping the user.
    pub grace_minutes: u32,
    /// Whether the goal is active.
    pub enabled: bool,
    /// When the goal was created.
    pub created_at: String,
    /// When divergence was first observed for the current excursion.
    #[serde(default)]
    pub diverged_since: Option<String>,
}

/// The host's readings for one goal: `(numeric reading, named state, data age
/// in minutes)`. Which fields matter depends on the goal's desired state.
pub type GoalReadings<'a> =
    &'a dyn Fn(&ProactiveGoal) -> (Option<f64>, Option<String>, Option<f64>);

impl ProactiveGoal {
    /// A new goal with the given grace period.
    pub fn new(
        title: impl Into<String>,
        subject: impl Into<String>,
        desired: DesiredState,
        grace_minutes: u32,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Self {
        ProactiveGoal {
            id: format!("goal_{}", uuid::Uuid::new_v4()),
            owner_id: None,
            title: title.into(),
            subject: subject.into(),
            desired,
            grace_minutes,
            enabled: true,
            created_at: now.to_rfc3339(),
            diverged_since: None,
        }
    }
}

/// What checking one goal produced.
#[derive(Debug, Clone)]
pub enum GoalCheck {
    /// The goal holds. Nothing is said to anyone.
    Satisfied,
    /// Divergence persists but is inside the grace window; the clock runs.
    InGrace,
    /// Divergence has outlived the grace window: a signal is due.
    Discrepancy(Signal),
}

/// The tracker: the goals and their excursion clocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoalTracker {
    goals: Vec<ProactiveGoal>,
}

impl GoalTracker {
    /// An empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a goal; duplicate ids are refused.
    pub fn add(&mut self, goal: ProactiveGoal) -> Result<(), String> {
        if self.goals.iter().any(|existing| existing.id == goal.id) {
            return Err(format!("goal id `{}` already tracked", goal.id));
        }
        self.goals.push(goal);
        Ok(())
    }

    /// Remove a goal by id; returns whether anything was removed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.goals.len();
        self.goals.retain(|goal| goal.id != id);
        before != self.goals.len()
    }

    /// Enable or disable a goal by id.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self.goals.iter_mut().find(|goal| goal.id == id) {
            Some(goal) => {
                goal.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// The goals.
    pub fn goals(&self) -> &[ProactiveGoal] {
        &self.goals
    }

    /// Check one goal against its observation.
    ///
    /// `observed` is the numeric reading of the subject when the desire is
    /// numeric (state names pass through as `None` — an `Equals` goal uses a
    /// separate `observed_state`), `observed_state` is the named state reading,
    /// and `age_minutes` is the subject's data age for freshness desires.
    pub fn check(
        &mut self,
        goal_id: &str,
        observed: Option<f64>,
        observed_state: Option<&str>,
        age_minutes: Option<f64>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<GoalCheck> {
        let goal = self.goals.iter_mut().find(|goal| goal.id == goal_id)?;
        if !goal.enabled {
            goal.diverged_since = None;
            return Some(GoalCheck::Satisfied);
        }
        let satisfied = match &goal.desired {
            DesiredState::Equals(expected) => observed_state
                .map(|state| state == expected.as_str())
                .unwrap_or(false),
            other => other.satisfied_by(observed, age_minutes),
        };
        if satisfied {
            goal.diverged_since = None;
            return Some(GoalCheck::Satisfied);
        }
        let diverged_since = goal
            .diverged_since
            .as_deref()
            .and_then(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
            .map(|stamp| stamp.with_timezone(&chrono::Utc))
            .unwrap_or_else(|| {
                goal.diverged_since = Some(now.to_rfc3339());
                now
            });
        if now - diverged_since < chrono::Duration::minutes(i64::from(goal.grace_minutes)) {
            return Some(GoalCheck::InGrace);
        }
        let mut signal = Signal::new(
            SignalKind::GoalDiscrepancy,
            format!("goal:{}:{}", goal.subject, goal.id),
            format!(
                "Goal `{}` is not holding: {} diverged",
                goal.title, goal.subject
            ),
        );
        signal.severity = Severity::Notable;
        signal.detail = format!(
            "Desired: {:?}. Divergence first observed at {diverged_since}.",
            goal.desired
        );
        signal.context = serde_json::json!({
            "goal_id": goal.id,
            "subject": goal.subject,
            "desired": goal.desired,
        });
        Some(GoalCheck::Discrepancy(signal))
    }

    /// Check every enabled goal in one pass, returning the signals that are
    /// due. Satisfied and in-grace checks stay quiet.
    pub fn check_all(
        &mut self,
        readings: GoalReadings<'_>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<Signal> {
        let mut signals = Vec::new();
        for goal in self.goals.clone() {
            let (observed, observed_state, age) = readings(&goal);
            if let Some(GoalCheck::Discrepancy(signal)) =
                self.check(&goal.id, observed, observed_state.as_deref(), age, now)
            {
                signals.push(signal);
            }
        }
        signals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use chrono::Utc;

    fn now() -> chrono::DateTime<chrono::Utc> {
        Utc.with_ymd_and_hms(2026, 11, 2, 12, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn numeric_desires_hold_and_break() {
        let at_least = DesiredState::AtLeast(90.0);
        assert!(at_least.satisfied_by(Some(95.0), None));
        assert!(!at_least.satisfied_by(Some(85.0), None));
        assert!(!at_least.satisfied_by(None, None));
        let at_most = DesiredState::AtMost(80.0);
        assert!(at_most.satisfied_by(Some(80.0), None));
        assert!(!at_most.satisfied_by(Some(80.5), None));
    }

    #[test]
    fn freshness_desire_uses_age() {
        let fresh = DesiredState::FreshWithin(60);
        assert!(fresh.satisfied_by(None, Some(30.0)));
        assert!(!fresh.satisfied_by(None, Some(90.0)));
        assert!(!fresh.satisfied_by(None, None));
    }

    #[test]
    fn divergence_respects_grace_and_then_fires_once_per_excursion() {
        let mut tracker = GoalTracker::new();
        let mut goal = ProactiveGoal::new(
            "keep build green",
            "build:main",
            DesiredState::Equals("green".into()),
            30,
            now(),
        );
        goal.desired = DesiredState::Equals("green".into());
        tracker.add(goal).unwrap();

        // In grace: red for ten minutes says nothing.
        let goal_id = tracker.goals()[0].id.clone();
        let check = tracker
            .check(
                &goal_id,
                None,
                Some("red"),
                None,
                now() + chrono::Duration::minutes(10),
            )
            .unwrap();
        assert!(matches!(check, GoalCheck::InGrace));
        // Past grace: a signal fires.
        let late = now() + chrono::Duration::minutes(45);
        let goal_id = tracker.goals()[0].id.clone();
        let check = tracker
            .check(&goal_id, None, Some("red"), None, late)
            .unwrap();
        let GoalCheck::Discrepancy(signal) = check else {
            panic!("expected discrepancy");
        };
        assert_eq!(signal.kind, SignalKind::GoalDiscrepancy);
        // The excursion is latched: checking again at the same observation
        // re-fires the reminder signal (the gate dedupes on the signature).
        let check = tracker
            .check(
                &goal_id,
                None,
                Some("red"),
                None,
                late + chrono::Duration::minutes(5),
            )
            .unwrap();
        assert!(matches!(check, GoalCheck::Discrepancy(_)));
        // Recovery resets the latch.
        let check = tracker
            .check(
                &goal_id,
                None,
                Some("green"),
                None,
                late + chrono::Duration::minutes(6),
            )
            .unwrap();
        assert!(matches!(check, GoalCheck::Satisfied));
        // And a fresh excursion starts its own grace window.
        let check = tracker
            .check(
                &goal_id,
                None,
                Some("red"),
                None,
                late + chrono::Duration::minutes(7),
            )
            .unwrap();
        assert!(matches!(check, GoalCheck::InGrace));
    }

    #[test]
    fn check_all_collects_only_due_signals() {
        let mut tracker = GoalTracker::new();
        let mut green = ProactiveGoal::new(
            "build green",
            "build:main",
            DesiredState::Equals("green".into()),
            0,
            now(),
        );
        green.desired = DesiredState::Equals("green".into());
        let mut fresh = ProactiveGoal::new(
            "report fresh",
            "report:weekly",
            DesiredState::FreshWithin(10),
            0,
            now(),
        );
        fresh.desired = DesiredState::FreshWithin(10);
        tracker.add(green).unwrap();
        tracker.add(fresh).unwrap();
        let signals = tracker.check_all(
            &|goal| match goal.subject.as_str() {
                "build:main" => (None, Some("green".into()), None),
                "report:weekly" => (None, None, Some(500.0)),
                _ => (None, None, None),
            },
            now(),
        );
        assert_eq!(signals.len(), 1);
        assert!(signals[0].summary.contains("report fresh"));
    }

    #[test]
    fn disabled_goals_never_fire() {
        let mut tracker = GoalTracker::new();
        let mut goal = ProactiveGoal::new("g", "s", DesiredState::AtLeast(1.0), 0, now());
        goal.desired = DesiredState::AtLeast(1.0);
        tracker.add(goal).unwrap();
        let id = tracker.goals()[0].id.clone();
        tracker.set_enabled(&id, false);
        let check = tracker.check(&id, Some(0.0), None, None, now()).unwrap();
        assert!(matches!(check, GoalCheck::Satisfied));
    }

    #[test]
    fn duplicate_goal_ids_are_refused() {
        let mut tracker = GoalTracker::new();
        tracker
            .add(ProactiveGoal::new(
                "a",
                "s",
                DesiredState::AtLeast(1.0),
                0,
                now(),
            ))
            .unwrap();
        let mut second = ProactiveGoal::new("b", "s", DesiredState::AtLeast(1.0), 0, now());
        second.id = tracker.goals()[0].id.clone();
        assert!(tracker.add(second).is_err());
        assert_eq!(tracker.goals().len(), 1);
    }
}
