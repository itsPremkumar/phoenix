//! Background and overnight operation.
//!
//! A bounded durable run can be paused, resumed, cancelled, budgeted and
//! reported on. Budgets are hard ceilings (wall-clock, steps, tokens, cost);
//! crossing one moves the run to a terminal `stopped`/`budget_exceeded` state so
//! an overnight job cannot run away.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Control state of a background run.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RunControlState {
    /// Scheduled but not started.
    Scheduled,
    /// Running.
    Running,
    /// Paused by operator or budget pause.
    Paused,
    /// Cancelled by operator.
    Cancelled,
    /// Stopped because a budget was exceeded.
    BudgetExceeded,
    /// Finished normally.
    Completed,
}

impl RunControlState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Cancelled => "cancelled",
            Self::BudgetExceeded => "budget_exceeded",
            Self::Completed => "completed",
        }
    }
    pub fn from_str(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "paused" => Self::Paused,
            "cancelled" => Self::Cancelled,
            "budget_exceeded" => Self::BudgetExceeded,
            "completed" => Self::Completed,
            _ => Self::Scheduled,
        }
    }
    /// A terminal state that bars further progress.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Cancelled | Self::BudgetExceeded | Self::Completed
        )
    }
}

/// Budget ceilings for a background run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunBudget {
    /// Wall-clock ceiling in seconds (0 = unbounded).
    pub max_seconds: i64,
    /// Maximum agent steps (0 = unbounded).
    pub max_steps: i64,
    /// Maximum input+output tokens (0 = unbounded).
    pub max_tokens: i64,
    /// Maximum spend in micros (0 = unbounded).
    pub max_cost_micros: i64,
}

impl Default for RunBudget {
    fn default() -> Self {
        Self {
            max_seconds: 0,
            max_steps: 0,
            max_tokens: 0,
            max_cost_micros: 0,
        }
    }
}

/// A live background-run control record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundRun {
    /// Phoenix record id (`background_run:<uuid>`).
    pub record_id: String,
    /// The underlying run id.
    pub run_id: String,
    /// Owning goal id, if any.
    pub goal_id: Option<String>,
    /// Control state.
    pub state: String,
    /// Serialised budget ceilings (JSON).
    pub budget: String,
    /// Steps executed so far.
    pub steps: i64,
    /// Tokens consumed so far.
    pub tokens: i64,
    /// Cost consumed so far, micros.
    pub cost_micros: i64,
    /// Last progress message.
    pub progress: Option<String>,
    /// Epoch ms when the run started (0 if not yet).
    pub started_at: i64,
    /// ISO timestamp.
    pub updated_at: String,
}

/// A progress report row for operator visibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressReport {
    /// Phoenix record id (`run_progress:<uuid>`).
    pub record_id: String,
    /// Owning background run id.
    pub background_run_id: String,
    /// Steps completed at report time.
    pub steps: i64,
    /// Tokens consumed at report time.
    pub tokens: i64,
    /// Cost consumed at report time, micros.
    pub cost_micros: i64,
    /// Human-readable progress message.
    pub message: Option<String>,
    /// ISO timestamp.
    pub created_at: String,
}

/// Owner-bound background/overnight run control.
#[async_trait]
pub trait OvernightRunRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn OvernightRunRepository>;

    /// Register a background run with its budget.
    async fn register(
        &self,
        run_id: &str,
        goal_id: Option<&str>,
        budget: &RunBudget,
    ) -> Result<BackgroundRun>;

    /// Transition control state.
    async fn set_state(
        &self,
        background_run_id: &str,
        state: RunControlState,
    ) -> Result<BackgroundRun>;

    /// Record progress and consumption against budgets.
    async fn report_progress(
        &self,
        background_run_id: &str,
        steps: i64,
        tokens: i64,
        cost_micros: i64,
        message: Option<&str>,
    ) -> Result<ProgressReport>;

    /// Enforce budgets; returns `None` if within budget, otherwise the state the
    /// run should move to.
    async fn enforce_budget(
        &self,
        background_run_id: &str,
    ) -> Result<Option<RunControlState>>;

    /// Fetch a background run.
    async fn get(&self, background_run_id: &str) -> Result<Option<BackgroundRun>>;

    /// List recent progress reports for a background run.
    async fn progress(
        &self,
        background_run_id: &str,
        limit: usize,
    ) -> Result<Vec<ProgressReport>>;
}

/// Validate a budget object.
pub fn validate_budget(budget: &RunBudget) -> Result<()> {
    if budget.max_seconds < 0
        || budget.max_steps < 0
        || budget.max_tokens < 0
        || budget.max_cost_micros < 0
    {
        return Err(PhoenixError::Invalid("budgets must be non-negative".into()));
    }
    Ok(())
}

/// Evaluate whether any ceiling is breached.
pub fn budget_breached(budget: &RunBudget, steps: i64, tokens: i64, cost_micros: i64, elapsed_s: i64) -> bool {
    if budget.max_steps > 0 && steps > budget.max_steps {
        return true;
    }
    if budget.max_tokens > 0 && tokens > budget.max_tokens {
        return true;
    }
    if budget.max_cost_micros > 0 && cost_micros > budget.max_cost_micros {
        return true;
    }
    if budget.max_seconds > 0 && elapsed_s > budget.max_seconds {
        return true;
    }
    false
}
