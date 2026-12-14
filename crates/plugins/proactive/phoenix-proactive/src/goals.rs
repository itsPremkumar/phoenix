use serde::{Deserialize, Serialize};

use crate::signal::{Severity, Signal, SignalKind};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesiredState {
    Equals(String),
    AtLeast(f64),
    AtMost(f64),
    FreshWithin(u32),
}

impl DesiredState {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveGoal {
    pub id: String,
    pub owner_id: Option<String>,
    pub title: String,
    pub subject: String,
    pub desired: DesiredState,
    pub grace_minutes: u32,
    pub enabled: bool,
    pub created_at: String,
    #[serde(default)]
    pub diverged_since: Option<String>,
}

pub type GoalReadings<'a> =
    &'a dyn Fn(&ProactiveGoal) -> (Option<f64>, Option<String>, Option<f64>);

impl ProactiveGoal {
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

#[derive(Debug, Clone)]
pub enum GoalCheck {
    Satisfied,
    InGrace,
    /// Boxed so a rare discrepancy does not size every check result.
    Discrepancy(Box<Signal>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoalTracker {
    goals: Vec<ProactiveGoal>,
}

impl GoalTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, goal: ProactiveGoal) -> Result<(), String> {
        if self.goals.iter().any(|existing| existing.id == goal.id) {
            return Err(format!("goal id `{}` already tracked", goal.id));
        }
        self.goals.push(goal);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.goals.len();
        self.goals.retain(|goal| goal.id != id);
        before != self.goals.len()
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self.goals.iter_mut().find(|goal| goal.id == id) {
            Some(goal) => {
                goal.enabled = enabled;
                true
            }
            None => false,
        }
    }

    pub fn goals(&self) -> &[ProactiveGoal] {
        &self.goals
    }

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
        Some(GoalCheck::Discrepancy(Box::new(signal)))
    }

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
                signals.push(*signal);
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
        let late = now() + chrono::Duration::minutes(45);
        let goal_id = tracker.goals()[0].id.clone();
        let check = tracker
            .check(&goal_id, None, Some("red"), None, late)
            .unwrap();
        let GoalCheck::Discrepancy(signal) = check else {
            panic!("expected discrepancy");
        };
        assert_eq!(signal.kind, SignalKind::GoalDiscrepancy);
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
