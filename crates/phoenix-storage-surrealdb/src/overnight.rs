//! SurrealDB adapter for background and overnight operation.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::overnight::{
    budget_breached, validate_budget, BackgroundRun, OvernightRunRepository, ProgressReport,
    RunBudget, RunControlState,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct BackgroundRunRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    goal_id: Option<String>,
    state: String,
    budget: String,
    steps: i64,
    tokens: i64,
    cost_micros: i64,
    progress: Option<String>,
    started_at: i64,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ProgressReportRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    background_run_id: String,
    steps: i64,
    tokens: i64,
    cost_micros: i64,
    message: Option<String>,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealOvernightRunRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealOvernightRunRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: BackgroundRunRecord) -> BackgroundRun {
        BackgroundRun {
            record_id: record.record_id,
            run_id: record.run_id,
            goal_id: record.goal_id,
            state: record.state,
            budget: record.budget,
            steps: record.steps,
            tokens: record.tokens,
            cost_micros: record.cost_micros,
            progress: record.progress,
            started_at: record.started_at,
            updated_at: record.updated_at.to_string(),
        }
    }

    fn progress_row(record: ProgressReportRecord) -> ProgressReport {
        ProgressReport {
            record_id: record.record_id,
            background_run_id: record.background_run_id,
            steps: record.steps,
            tokens: record.tokens,
            cost_micros: record.cost_micros,
            message: record.message,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl OvernightRunRepository for SurrealOvernightRunRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn OvernightRunRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn register(
        &self,
        run_id: &str,
        goal_id: Option<&str>,
        budget: &RunBudget,
    ) -> Result<BackgroundRun> {
        validate_budget(budget)?;
        let budget_json = serde_json::to_string(budget)
            .map_err(|error| PhoenixError::Invalid(format!("cannot serialise budget: {error}")))?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<BackgroundRunRecord> = self
            .engine
            .query_with::<BackgroundRunRecord>(
                r#"
                CREATE type::record('background_run', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    run_id: $run,
                    goal_id: $goal,
                    state: 'scheduled',
                    budget: $budget,
                    steps: 0,
                    tokens: 0,
                    cost_micros: 0,
                    progress: NONE,
                    started_at: 0,
                    updated_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("run", value(run_id.to_owned())),
                    ("goal", optional(goal_id.map(str::to_owned))),
                    ("budget", value(budget_json)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("register returned no record".into()))
    }

    async fn set_state(
        &self,
        background_run_id: &str,
        state: RunControlState,
    ) -> Result<BackgroundRun> {
        let started_at = if state == RunControlState::Running {
            now_ms()
        } else {
            0
        };
        let updated: Vec<BackgroundRunRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('background_run', $id) SET state = $state, updated_at = time::now() RETURN AFTER;",
                vec![
                    ("id", value(background_run_id.to_owned())),
                    ("state", value(state.as_str().to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let _ = started_at;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("set_state returned no record".into()))
    }

    async fn report_progress(
        &self,
        background_run_id: &str,
        steps: i64,
        tokens: i64,
        cost_micros: i64,
        message: Option<&str>,
    ) -> Result<ProgressReport> {
        let id = phoenix_core::EventId::new().to_string();
        let reports: Vec<ProgressReportRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('run_progress', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    background_run_id: $br,
                    steps: $steps,
                    tokens: $tokens,
                    cost_micros: $cost,
                    message: $message,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("br", value(background_run_id.to_owned())),
                    ("steps", value(steps)),
                    ("tokens", value(tokens)),
                    ("cost", value(cost_micros)),
                    ("message", optional(message.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        self.engine
            .query_with::<BackgroundRunRecord>(
                "UPDATE type::record('background_run', $id) SET steps = $steps, tokens = $tokens, cost_micros = $cost, progress = $message, updated_at = time::now() RETURN AFTER;",
                vec![
                    ("id", value(background_run_id.to_owned())),
                    ("steps", value(steps)),
                    ("tokens", value(tokens)),
                    ("cost", value(cost_micros)),
                    ("message", optional(message.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        reports
            .into_iter()
            .next()
            .map(Self::progress_row)
            .ok_or_else(|| PhoenixError::Storage("report_progress returned no record".into()))
    }

    async fn enforce_budget(&self, background_run_id: &str) -> Result<Option<RunControlState>> {
        let current: Vec<BackgroundRunRecord> = self
            .engine
            .query_with(
                "SELECT * FROM background_run WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(background_run_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let record = current.into_iter().next().ok_or_else(|| {
            PhoenixError::Invalid(format!("no background run {background_run_id}"))
        })?;
        let budget: RunBudget = serde_json::from_str(&record.budget)
            .map_err(|error| PhoenixError::Storage(format!("corrupt budget: {error}")))?;
        let elapsed = if record.started_at > 0 {
            ((now_ms() - record.started_at) / 1000).max(0)
        } else {
            0
        };
        if budget_breached(
            &budget,
            record.steps,
            record.tokens,
            record.cost_micros,
            elapsed,
        ) {
            return Ok(Some(RunControlState::BudgetExceeded));
        }
        Ok(None)
    }

    async fn get(&self, background_run_id: &str) -> Result<Option<BackgroundRun>> {
        let rows: Vec<BackgroundRunRecord> = self
            .engine
            .query_with(
                "SELECT * FROM background_run WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(background_run_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn progress(&self, background_run_id: &str, limit: usize) -> Result<Vec<ProgressReport>> {
        let limit = limit.clamp(1, 1000) as i64;
        let rows: Vec<ProgressReportRecord> = self
            .engine
            .query_with(
                "SELECT * FROM run_progress WHERE owner_id = $owner AND background_run_id = $br ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("br", value(background_run_id.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::progress_row).collect())
    }
}

/// Current wall-clock in epoch milliseconds.
pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
