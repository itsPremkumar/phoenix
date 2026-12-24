use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, PoisonError,
};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::{PhoenixError, Result};
use crate::model::Usage;
use crate::num::{count_as_f64, rounded_to_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[expect(
    clippy::struct_field_names,
    reason = "the shared `max` prefix names the limit dimension; renaming ripples across the workspace and is tracked as a follow-up"
)]
pub struct Budget {
    pub max_input_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub max_total_tokens: Option<u64>,
    pub max_cost_micros: Option<u64>,
    pub max_steps: Option<u64>,
    pub max_tool_calls: Option<u64>,
    pub max_wall_clock_secs: Option<u64>,
}

impl Budget {
    #[must_use]
    pub fn interactive() -> Self {
        Self {
            max_total_tokens: Some(400_000),
            max_cost_micros: Some(2_000_000),
            max_steps: Some(60),
            max_tool_calls: Some(120),
            max_wall_clock_secs: Some(900),
            ..Default::default()
        }
    }

    #[must_use]
    pub fn subagent() -> Self {
        Self {
            max_total_tokens: Some(120_000),
            max_cost_micros: Some(500_000),
            max_steps: Some(24),
            max_tool_calls: Some(40),
            max_wall_clock_secs: Some(600),
            ..Default::default()
        }
    }

    #[must_use]
    pub fn is_unlimited(&self) -> bool {
        self.max_input_tokens.is_none()
            && self.max_output_tokens.is_none()
            && self.max_total_tokens.is_none()
            && self.max_cost_micros.is_none()
            && self.max_steps.is_none()
            && self.max_tool_calls.is_none()
            && self.max_wall_clock_secs.is_none()
    }

    #[must_use]
    pub fn most_restrictive(self, other: Self) -> Self {
        fn min_dim(a: Option<u64>, b: Option<u64>) -> Option<u64> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
        }
        Self {
            max_input_tokens: min_dim(self.max_input_tokens, other.max_input_tokens),
            max_output_tokens: min_dim(self.max_output_tokens, other.max_output_tokens),
            max_total_tokens: min_dim(self.max_total_tokens, other.max_total_tokens),
            max_cost_micros: min_dim(self.max_cost_micros, other.max_cost_micros),
            max_steps: min_dim(self.max_steps, other.max_steps),
            max_tool_calls: min_dim(self.max_tool_calls, other.max_tool_calls),
            max_wall_clock_secs: min_dim(self.max_wall_clock_secs, other.max_wall_clock_secs),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BudgetSnapshot {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    /// Cost still reserved by in-flight calls when the checkpoint was taken.
    /// Restored as a live reservation so a resumed run cannot spend the same
    /// headroom twice. `#[serde(default)]` keeps older snapshots readable.
    #[serde(default)]
    pub reserved_cost_micros: u64,
    /// Fail-closed marker: a dispatched cost was indeterminate and must be
    /// reconciled before further capped work. Persisted across approval resume
    /// so the flag cannot be reset by rebuilding a tracker. Older snapshots
    /// default to `false` because the marker did not exist when they were made.
    #[serde(default)]
    pub cost_indeterminate: bool,
    pub steps: u64,
    pub tool_calls: u64,
    pub elapsed_ms: u64,
}

impl BudgetSnapshot {
    #[must_use]
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    #[must_use]
    pub fn cost_usd(&self) -> f64 {
        count_as_f64(self.cost_micros) / 1_000_000.0
    }
}

#[derive(Debug)]
pub struct BudgetTracker {
    budget: Budget,
    input_tokens: AtomicU64,
    output_tokens: AtomicU64,
    cost_micros: AtomicU64,
    reserved_cost_micros: Mutex<u64>,
    uncertain_cost: AtomicBool,
    steps: AtomicU64,
    tool_calls: AtomicU64,
    elapsed_before: Duration,
    started: Instant,
}

impl BudgetTracker {
    #[must_use]
    pub fn new(budget: Budget) -> Self {
        Self {
            budget,
            input_tokens: AtomicU64::new(0),
            output_tokens: AtomicU64::new(0),
            cost_micros: AtomicU64::new(0),
            reserved_cost_micros: Mutex::new(0),
            uncertain_cost: AtomicBool::new(false),
            steps: AtomicU64::new(0),
            tool_calls: AtomicU64::new(0),
            elapsed_before: Duration::ZERO,
            started: Instant::now(),
        }
    }

    #[must_use]
    pub fn from_snapshot(budget: Budget, snapshot: BudgetSnapshot) -> Self {
        Self {
            budget,
            input_tokens: AtomicU64::new(snapshot.input_tokens),
            output_tokens: AtomicU64::new(snapshot.output_tokens),
            cost_micros: AtomicU64::new(snapshot.cost_micros),
            // Fail-closed state must survive the checkpoint/resume boundary;
            // resetting either field here would let a resumed run spend past
            // `max_cost_usd` with unmeasured or double-counted spend.
            reserved_cost_micros: Mutex::new(snapshot.reserved_cost_micros),
            uncertain_cost: AtomicBool::new(snapshot.cost_indeterminate),
            steps: AtomicU64::new(snapshot.steps),
            tool_calls: AtomicU64::new(snapshot.tool_calls),
            elapsed_before: Duration::from_millis(snapshot.elapsed_ms),
            started: Instant::now(),
        }
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    pub fn elapsed(&self) -> Duration {
        self.elapsed_before.saturating_add(self.started.elapsed())
    }

    pub fn snapshot(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            input_tokens: self.input_tokens.load(Ordering::Relaxed),
            output_tokens: self.output_tokens.load(Ordering::Relaxed),
            cost_micros: self.cost_micros.load(Ordering::Relaxed),
            reserved_cost_micros: *self
                .reserved_cost_micros
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            cost_indeterminate: self.uncertain_cost.load(Ordering::Acquire),
            steps: self.steps.load(Ordering::Relaxed),
            tool_calls: self.tool_calls.load(Ordering::Relaxed),
            elapsed_ms: u64::try_from(self.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// Fails closed when any configured budget dimension is exhausted.
    ///
    /// # Errors
    ///
    /// Returns [`PhoenixError::BudgetExhausted`] when a token, cost, step,
    /// tool-call or wall-clock limit is reached, or when a dispatched cost is
    /// indeterminate and must be reconciled first.
    pub fn check(&self) -> Result<()> {
        let snap = self.snapshot();
        if let Some(limit) = self.budget.max_input_tokens {
            if snap.input_tokens >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "input tokens {} >= limit {}",
                    snap.input_tokens, limit
                )));
            }
        }
        if let Some(limit) = self.budget.max_output_tokens {
            if snap.output_tokens >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "output tokens {} >= limit {}",
                    snap.output_tokens, limit
                )));
            }
        }
        if let Some(limit) = self.budget.max_total_tokens {
            if snap.total_tokens() >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "total tokens {} >= limit {}",
                    snap.total_tokens(),
                    limit
                )));
            }
        }
        if let Some(limit) = self.budget.max_cost_micros {
            let reserved = *self
                .reserved_cost_micros
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.uncertain_cost.load(Ordering::Acquire) {
                return Err(PhoenixError::BudgetExhausted(
                    "a dispatched model cost is indeterminate; reconcile it before spending again"
                        .into(),
                ));
            }
            if snap.cost_micros.saturating_add(reserved) >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "cost ${:.4} >= limit ${:.4}",
                    snap.cost_usd(),
                    count_as_f64(limit) / 1_000_000.0
                )));
            }
        }
        if let Some(limit) = self.budget.max_steps {
            if snap.steps >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "steps {} >= limit {}",
                    snap.steps, limit
                )));
            }
        }
        if let Some(limit) = self.budget.max_tool_calls {
            if snap.tool_calls >= limit {
                return Err(PhoenixError::BudgetExhausted(format!(
                    "tool calls {} >= limit {}",
                    snap.tool_calls, limit
                )));
            }
        }
        if let Some(limit) = self.budget.max_wall_clock_secs {
            self.check_wall_clock_limit(limit)?;
        }
        Ok(())
    }

    /// Fails closed when the wall-clock budget is exhausted.
    ///
    /// # Errors
    ///
    /// Returns [`PhoenixError::BudgetExhausted`] when the elapsed time has
    /// reached `max_wall_clock_secs`.
    pub fn check_wall_clock(&self) -> Result<()> {
        if let Some(limit) = self.budget.max_wall_clock_secs {
            self.check_wall_clock_limit(limit)?;
        }
        Ok(())
    }

    fn check_wall_clock_limit(&self, limit: u64) -> Result<()> {
        let elapsed = self.elapsed().as_secs();
        if elapsed >= limit {
            return Err(PhoenixError::BudgetExhausted(format!(
                "wall clock {elapsed}s >= limit {limit}s"
            )));
        }
        Ok(())
    }

    pub fn record_step(&self) {
        self.steps.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_tool_call(&self) {
        self.tool_calls.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_usage(&self, usage: &Usage) {
        let _reserved = self
            .reserved_cost_micros
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.record_usage_inner(usage);
    }

    fn record_usage_inner(&self, usage: &Usage) {
        self.input_tokens
            .fetch_add(usage.input_tokens, Ordering::Relaxed);
        self.output_tokens
            .fetch_add(usage.output_tokens, Ordering::Relaxed);
        match usage.cost_usd() {
            // Finite, non-negative cost is a real observation. Anything else
            // (NaN, Infinity, negative, or absent) is unknown — never a free
            // request. Mark it indeterminate so further capped work is refused.
            Some(cost) if cost.is_finite() && cost >= 0.0 => {
                let micros = rounded_to_u64(cost * 1_000_000.0);
                self.cost_micros.fetch_add(micros, Ordering::Relaxed);
            }
            _ => self.uncertain_cost.store(true, Ordering::Release),
        }
    }

    /// Reserves an upper-bound cost while holding the tracker lock.
    ///
    /// # Errors
    ///
    /// Returns [`PhoenixError::BudgetExhausted`] when the budget is already
    /// exhausted, when the reservation would overflow, or when the request
    /// plus concurrent reservations would exceed the monetary limit.
    pub fn reserve_cost(self: &Arc<Self>, upper_micros: u64) -> Result<CostReservation> {
        self.check()?;
        let mut reserved = self
            .reserved_cost_micros
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(limit) = self.budget.max_cost_micros {
            let required = self
                .cost_micros
                .load(Ordering::Acquire)
                .saturating_add(*reserved)
                .checked_add(upper_micros)
                .ok_or_else(|| {
                    PhoenixError::BudgetExhausted("model cost reservation overflow".into())
                })?;
            if self.uncertain_cost.load(Ordering::Acquire) || required > limit {
                return Err(PhoenixError::BudgetExhausted(
                    "model request and concurrent reservations exceed the monetary limit".into(),
                ));
            }
        }
        *reserved = reserved.checked_add(upper_micros).ok_or_else(|| {
            PhoenixError::BudgetExhausted("model cost reservation overflow".into())
        })?;
        Ok(CostReservation {
            tracker: self.clone(),
            upper_micros: Some(upper_micros),
        })
    }

    pub fn cost_is_indeterminate(&self) -> bool {
        self.uncertain_cost.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub struct CostReservation {
    tracker: Arc<BudgetTracker>,
    upper_micros: Option<u64>,
}

impl CostReservation {
    /// Records the measured usage and releases the reservation.
    ///
    /// # Errors
    ///
    /// Returns [`PhoenixError::BudgetExhausted`] when the usage carries no
    /// valid, finite, non-negative cost measurement.
    pub fn settle(mut self, usage: &Usage) -> Result<()> {
        if usage
            .cost_usd()
            .is_none_or(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err(PhoenixError::BudgetExhausted(
                "provider usage has no valid cost measurement or configured estimate".into(),
            ));
        }
        let mut reserved = self
            .tracker
            .reserved_cost_micros
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.tracker.record_usage_inner(usage);
        *reserved = reserved.saturating_sub(self.upper_micros.take().unwrap_or(0));
        Ok(())
    }

    pub fn release_unspent(mut self) {
        let mut reserved = self
            .tracker
            .reserved_cost_micros
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *reserved = reserved.saturating_sub(self.upper_micros.take().unwrap_or(0));
    }
}

impl Drop for CostReservation {
    fn drop(&mut self) {
        if let Some(upper) = self.upper_micros.take() {
            let mut reserved = self
                .tracker
                .reserved_cost_micros
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.tracker.cost_micros.fetch_add(upper, Ordering::AcqRel);
            *reserved = reserved.saturating_sub(upper);
            if upper > 0 {
                self.tracker.uncertain_cost.store(true, Ordering::Release);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DailyBudget {
    pub user_daily_micros: Option<u64>,
    pub project_daily_micros: Option<u64>,
    pub warn_at: f64,
    pub pause_at: f64,
    pub overestimate_factor: f64,
}

impl Default for DailyBudget {
    fn default() -> Self {
        Self {
            user_daily_micros: None,
            project_daily_micros: None,
            warn_at: 0.75,
            pause_at: 0.90,
            overestimate_factor: 1.20,
        }
    }
}

impl DailyBudget {
    #[must_use]
    pub fn unlimited() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn state(&self, spent_micros: u64, limit_micros: Option<u64>) -> BudgetState {
        let Some(limit) = limit_micros else {
            return BudgetState::Unlimited;
        };
        if limit == 0 {
            return BudgetState::Paused;
        }
        let fraction = count_as_f64(spent_micros) / count_as_f64(limit);
        if fraction >= self.pause_at {
            BudgetState::Paused
        } else if fraction >= self.warn_at {
            BudgetState::Warned
        } else {
            BudgetState::WithinLimit
        }
    }

    #[must_use]
    pub fn reserve(&self, micros: u64) -> u64 {
        if !self.overestimate_factor.is_finite() || self.overestimate_factor <= 0.0 {
            return micros;
        }
        rounded_to_u64(count_as_f64(micros) * self.overestimate_factor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetState {
    Unlimited,
    WithinLimit,
    Warned,
    Paused,
}

impl BudgetState {
    #[must_use]
    pub fn should_warn(self) -> bool {
        matches!(self, BudgetState::Warned)
    }

    #[must_use]
    pub fn should_pause(self) -> bool {
        matches!(self, BudgetState::Paused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_cost_reservations_cannot_share_the_same_headroom() {
        let tracker = Arc::new(BudgetTracker::new(Budget {
            max_cost_micros: Some(100),
            ..Default::default()
        }));
        let first = tracker.reserve_cost(70).unwrap();
        assert!(tracker.reserve_cost(40).is_err());
        first
            .settle(&Usage {
                reported_cost_usd: Some(0.000_050),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(tracker.snapshot().cost_micros, 50);
        tracker.reserve_cost(50).unwrap().release_unspent();
        assert_eq!(tracker.snapshot().cost_micros, 50);
    }

    #[test]
    fn dropped_dispatched_cost_is_indeterminate_not_free() {
        let tracker = Arc::new(BudgetTracker::new(Budget {
            max_cost_micros: Some(1000),
            ..Default::default()
        }));
        drop(tracker.reserve_cost(200).unwrap());
        assert_eq!(tracker.snapshot().cost_micros, 200);
        assert!(tracker.cost_is_indeterminate());
        assert!(tracker.reserve_cost(1).is_err());
    }

    #[test]
    fn an_invalid_cost_is_indeterminate_not_free() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            let tracker = Arc::new(BudgetTracker::new(Budget {
                max_cost_micros: Some(1_000),
                ..Default::default()
            }));
            tracker.record_usage(&Usage {
                input_tokens: 10,
                output_tokens: 5,
                reported_cost_usd: Some(invalid),
                ..Default::default()
            });
            let snap = tracker.snapshot();
            assert_eq!(snap.input_tokens, 10);
            assert_eq!(snap.output_tokens, 5);
            assert_eq!(snap.cost_micros, 0);
            assert!(tracker.cost_is_indeterminate());
            assert!(tracker.check().is_err());
        }
    }

    #[test]
    fn invalid_usage_does_not_release_a_reserved_cost() {
        let tracker = Arc::new(BudgetTracker::new(Budget {
            max_cost_micros: Some(1000),
            ..Default::default()
        }));
        assert!(tracker
            .reserve_cost(100)
            .unwrap()
            .settle(&Usage::default())
            .is_err());
        assert_eq!(tracker.snapshot().cost_micros, 100);
        assert!(tracker.cost_is_indeterminate());
    }

    #[test]
    fn a_daily_budget_with_no_limit_is_unlimited() {
        let budget = DailyBudget::unlimited();
        assert_eq!(budget.state(1_000_000, None), BudgetState::Unlimited);
        assert!(!BudgetState::Unlimited.should_pause());
    }

    #[test]
    fn a_daily_budget_warns_before_it_pauses() {
        let budget = DailyBudget::default();
        assert_eq!(budget.state(700, Some(1_000)), BudgetState::WithinLimit);
        assert_eq!(budget.state(800, Some(1_000)), BudgetState::Warned);
        assert!(BudgetState::Warned.should_warn());
        assert!(!BudgetState::Warned.should_pause());
        assert_eq!(budget.state(950, Some(1_000)), BudgetState::Paused);
        assert!(BudgetState::Paused.should_pause());
    }

    #[test]
    fn a_zero_daily_limit_is_a_limit_not_an_unlimited_budget() {
        let budget = DailyBudget::default();
        assert_eq!(budget.state(0, Some(0)), BudgetState::Paused);
    }

    #[test]
    fn a_reservation_is_pessimistic_by_the_overestimate_factor() {
        let budget = DailyBudget::default();
        assert_eq!(budget.reserve(100), 120);
        assert_eq!(budget.reserve(0), 0);
    }

    #[test]
    fn a_broken_overestimate_factor_reserves_the_estimate_itself() {
        let budget = DailyBudget {
            overestimate_factor: 0.0,
            ..Default::default()
        };
        assert_eq!(budget.reserve(100), 100);
        let budget = DailyBudget {
            overestimate_factor: f64::NAN,
            ..Default::default()
        };
        assert_eq!(budget.reserve(100), 100);
    }

    #[test]
    fn most_restrictive_takes_the_tighter_limit_per_dimension() {
        let host = Budget {
            max_total_tokens: Some(10_000),
            max_steps: Some(50),
            ..Default::default()
        };
        let bot = Budget {
            max_total_tokens: Some(2_000),
            max_steps: Some(80),
            max_cost_micros: Some(100),
            ..Default::default()
        };
        let merged = host.most_restrictive(bot);
        assert_eq!(merged.max_total_tokens, Some(2_000));
        assert_eq!(merged.max_steps, Some(50));
        assert_eq!(merged.max_cost_micros, Some(100));
        assert_eq!(merged.max_tool_calls, None);
    }

    #[test]
    fn most_restrictive_never_widens_an_unlimited_host() {
        let merged = Budget::default().most_restrictive(Budget::subagent());
        assert_eq!(merged, Budget::subagent());
        let merged = Budget::subagent().most_restrictive(Budget::default());
        assert_eq!(merged, Budget::subagent());
    }

    #[test]
    fn unlimited_budget_never_blocks() {
        let tracker = BudgetTracker::new(Budget::default());
        for _ in 0..1_000 {
            tracker.record_step();
        }
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn step_limit_is_enforced_before_overflow() {
        let tracker = BudgetTracker::new(Budget {
            max_steps: Some(2),
            ..Default::default()
        });
        tracker.record_step();
        assert!(tracker.check().is_ok());
        tracker.record_step();
        let err = tracker.check().unwrap_err();
        assert!(matches!(err, PhoenixError::BudgetExhausted(_)));
    }

    #[test]
    fn token_accounting_accumulates() {
        let tracker = BudgetTracker::new(Budget {
            max_total_tokens: Some(100),
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 40,
            output_tokens: 20,
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        });
        assert_eq!(tracker.snapshot().total_tokens(), 75);
        assert!(tracker.check().is_ok());
        tracker.record_usage(&Usage {
            input_tokens: 30,
            output_tokens: 0,
            ..Default::default()
        });
        assert!(tracker.check().is_err());
    }

    #[test]
    fn cost_is_accumulated_in_micros() {
        let tracker = BudgetTracker::new(Budget {
            max_cost_micros: Some(1_000_000),
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 1,
            output_tokens: 1,
            reported_cost_usd: Some(0.25),
            ..Default::default()
        });
        assert_eq!(tracker.snapshot().cost_micros, 250_000);
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn wall_clock_limit_uses_elapsed_time() {
        let tracker = BudgetTracker::new(Budget {
            max_wall_clock_secs: Some(0),
            ..Default::default()
        });
        assert!(tracker.check().is_err());
    }

    #[test]
    fn restoring_snapshot_preserves_accounting_and_elapsed_budget() {
        let snapshot = BudgetSnapshot {
            input_tokens: 11,
            output_tokens: 7,
            cost_micros: 23,
            reserved_cost_micros: 0,
            cost_indeterminate: false,
            steps: 2,
            tool_calls: 3,
            elapsed_ms: 4_000,
        };
        let tracker = BudgetTracker::from_snapshot(
            Budget {
                max_steps: Some(5),
                max_tool_calls: Some(5),
                max_wall_clock_secs: Some(10),
                ..Default::default()
            },
            snapshot,
        );
        let restored = tracker.snapshot();
        assert_eq!(restored.input_tokens, 11);
        assert_eq!(restored.output_tokens, 7);
        assert_eq!(restored.cost_micros, 23);
        assert_eq!(restored.steps, 2);
        assert_eq!(restored.tool_calls, 3);
        assert!(restored.elapsed_ms >= 4_000);
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn wall_clock_only_check_allows_an_already_counted_approved_call() {
        let tracker = BudgetTracker::from_snapshot(
            Budget {
                max_tool_calls: Some(1),
                max_steps: Some(1),
                max_wall_clock_secs: Some(10),
                ..Default::default()
            },
            BudgetSnapshot {
                input_tokens: 0,
                output_tokens: 0,
                cost_micros: 0,
                reserved_cost_micros: 0,
                cost_indeterminate: false,
                steps: 1,
                tool_calls: 1,
                elapsed_ms: 1,
            },
        );
        assert!(tracker.check().is_err());
        assert!(tracker.check_wall_clock().is_ok());
    }

    #[test]
    fn snapshot_round_trip_preserves_indeterminate_cost_and_reservation() {
        let budget = Budget {
            max_cost_micros: Some(1_000),
            ..Default::default()
        };
        let tracker = Arc::new(BudgetTracker::new(budget));
        let reservation = tracker.reserve_cost(80).expect("headroom for a call");
        tracker.record_usage(&Usage {
            reported_cost_usd: Some(f64::NAN),
            ..Default::default()
        });
        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.reserved_cost_micros, 80);
        assert!(snapshot.cost_indeterminate);
        drop(reservation);

        let round_tripped = serde_json::from_str::<BudgetSnapshot>(
            &serde_json::to_string(&snapshot).expect("serialize snapshot"),
        )
        .expect("deserialize snapshot");
        assert_eq!(round_tripped, snapshot);

        let restored = BudgetTracker::from_snapshot(budget, round_tripped);
        let restored_snapshot = restored.snapshot();
        assert_eq!(restored_snapshot.reserved_cost_micros, 80);
        assert!(restored_snapshot.cost_indeterminate);
        assert!(restored.cost_is_indeterminate());
        assert!(
            restored.check().is_err(),
            "an indeterminate cost stays fail-closed after resume"
        );
    }

    #[test]
    fn resume_from_snapshot_keeps_fail_closed_state_and_cannot_spend_past_the_cap() {
        let budget = Budget {
            max_cost_micros: Some(100),
            ..Default::default()
        };
        let base = BudgetSnapshot {
            input_tokens: 0,
            output_tokens: 0,
            cost_micros: 60,
            reserved_cost_micros: 30,
            cost_indeterminate: false,
            steps: 0,
            tool_calls: 0,
            elapsed_ms: 0,
        };
        let restored = Arc::new(BudgetTracker::from_snapshot(budget, base));
        let snap = restored.snapshot();
        assert_eq!(snap.cost_micros, 60);
        assert_eq!(snap.reserved_cost_micros, 30);
        assert!(!snap.cost_indeterminate);
        assert!(restored.check().is_ok(), "60 + 30 leaves 10 of headroom");
        assert!(
            restored.reserve_cost(11).is_err(),
            "the resumed run cannot reserve past the remaining headroom"
        );

        let indeterminate = BudgetTracker::from_snapshot(
            budget,
            BudgetSnapshot {
                cost_indeterminate: true,
                ..base
            },
        );
        assert!(indeterminate.cost_is_indeterminate());
        assert!(indeterminate.check().is_err());
        assert!(Arc::new(indeterminate).reserve_cost(1).is_err());
    }

    #[test]
    fn an_old_snapshot_without_cost_fields_deserializes_with_safe_defaults() {
        let legacy = r#"{"input_tokens":1,"output_tokens":2,"cost_micros":3,"steps":4,"tool_calls":5,"elapsed_ms":6}"#;
        let snapshot: BudgetSnapshot =
            serde_json::from_str(legacy).expect("an older checkpoint still loads");
        assert_eq!(snapshot.reserved_cost_micros, 0);
        assert!(!snapshot.cost_indeterminate);
        assert_eq!(snapshot.total_tokens(), 3);
    }
}
