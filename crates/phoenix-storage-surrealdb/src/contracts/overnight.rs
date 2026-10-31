//! Owner-scoped background run controls, budgets, and progress repository contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RunControlState {
    Scheduled,
    Running,
    Paused,
    Cancelled,
    BudgetExceeded,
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
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Cancelled | Self::BudgetExceeded | Self::Completed
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunBudget {
    pub max_seconds: i64,
    pub max_steps: i64,
    pub max_tokens: i64,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundRun {
    pub record_id: String,
    pub run_id: String,
    pub goal_id: Option<String>,
    pub state: String,
    pub budget: String,
    pub steps: i64,
    pub tokens: i64,
    pub cost_micros: i64,
    pub progress: Option<String>,
    pub started_at: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressReport {
    pub record_id: String,
    pub background_run_id: String,
    pub steps: i64,
    pub tokens: i64,
    pub cost_micros: i64,
    pub message: Option<String>,
    pub created_at: String,
}

#[async_trait]
pub trait OvernightRunRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn OvernightRunRepository>;
    async fn register(
        &self,
        run_id: &str,
        goal_id: Option<&str>,
        budget: &RunBudget,
    ) -> Result<BackgroundRun>;
    async fn set_state(
        &self,
        background_run_id: &str,
        state: RunControlState,
    ) -> Result<BackgroundRun>;
    async fn report_progress(
        &self,
        background_run_id: &str,
        steps: i64,
        tokens: i64,
        cost_micros: i64,
        message: Option<&str>,
    ) -> Result<ProgressReport>;
    async fn enforce_budget(&self, background_run_id: &str) -> Result<Option<RunControlState>>;
    async fn get(&self, background_run_id: &str) -> Result<Option<BackgroundRun>>;
    async fn progress(&self, background_run_id: &str, limit: usize) -> Result<Vec<ProgressReport>>;
}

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

pub fn budget_breached(
    budget: &RunBudget,
    steps: i64,
    tokens: i64,
    cost_micros: i64,
    elapsed_s: i64,
) -> bool {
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
