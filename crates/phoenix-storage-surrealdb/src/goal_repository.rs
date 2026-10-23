//! SurrealDB goal loop repository.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{GoalLoop, GoalLoopTurn, GoalRepository, GoalState, Judgement, Verdict};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::{SurrealCoreStore, SurrealResult};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalLoopRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    objective: String,
    acceptance: String,
    state: String,
    max_turns: i64,
    turns_used: i64,
    last_verdict: Option<String>,
    last_reason: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalLoopTurnRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_loop_id: RecordId,
    turn: i64,
    run_id: Option<RecordId>,
    verdict: String,
    reason: Option<String>,
    raw_verdict: Option<String>,
    created_at: Datetime,
}

fn storage(error: impl std::fmt::Display) -> PhoenixError {
    PhoenixError::Storage(error.to_string())
}

fn goal_loop_to_row(record: GoalLoopRecord) -> GoalLoop {
    let thread_id = match record.thread_id.key {
        surrealdb::types::RecordIdKey::String(value) => value,
        surrealdb::types::RecordIdKey::Uuid(value) => value.to_string(),
        surrealdb::types::RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(&other).unwrap_or_default(),
    };
    GoalLoop {
        id: record.record_id,
        thread_id,
        objective: record.objective,
        acceptance: serde_json::from_str(&record.acceptance).unwrap_or_default(),
        state: GoalState::parse(&record.state),
        max_turns: record.max_turns as u32,
        turns_used: record.turns_used as u32,
        last_verdict: record.last_verdict,
        last_reason: record.last_reason,
        owner_id: Some(record.owner_id),
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.to_string(),
    }
}

fn goal_turn_to_row(record: GoalLoopTurnRecord) -> GoalLoopTurn {
    let goal_loop_id = match record.goal_loop_id.key {
        surrealdb::types::RecordIdKey::String(value) => value,
        surrealdb::types::RecordIdKey::Uuid(value) => value.to_string(),
        surrealdb::types::RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(&other).unwrap_or_default(),
    };
    let run_id = record.run_id.as_ref().and_then(|rid| match &rid.key {
        surrealdb::types::RecordIdKey::String(value) => Some(value.clone()),
        surrealdb::types::RecordIdKey::Uuid(value) => Some(value.to_string()),
        surrealdb::types::RecordIdKey::Number(value) => Some(value.to_string()),
        other => Some(serde_json::to_string(other).unwrap_or_default()),
    });
    GoalLoopTurn {
        id: record.record_id,
        goal_loop_id,
        turn: record.turn as u32,
        run_id,
        verdict: record.verdict,
        reason: record.reason,
        raw_verdict: record.raw_verdict,
        created_at: record.created_at.to_string(),
    }
}

#[derive(Clone)]
pub struct SurrealGoalRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealGoalRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }
}

#[async_trait]
impl GoalRepository for SurrealGoalRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> Result<String> {
        self.core
            .create_goal_loop_for_owner(
                thread_id,
                objective,
                acceptance,
                max_turns,
                owner_id.unwrap_or(&self.owner_id),
            )
            .await
            .map_err(storage)
    }

    async fn active_goal_loop(&self, thread_id: &str) -> Result<Option<GoalLoop>> {
        let record = self
            .core
            .active_goal_loop_for_owner(thread_id, &self.owner_id)
            .await
            .map_err(storage)?;
        Ok(record.map(goal_loop_to_row))
    }

    async fn get_goal_loop(&self, id: &str) -> Result<Option<GoalLoop>> {
        let record = self
            .core
            .get_goal_loop_for_owner(id, &self.owner_id)
            .await
            .map_err(storage)?;
        Ok(record.map(goal_loop_to_row))
    }

    async fn list_goal_loops(&self, thread_id: &str) -> Result<Vec<GoalLoop>> {
        let records: Vec<GoalLoopRecord> = self
            .core
            .list_goal_loops_for_owner(thread_id, &self.owner_id)
            .await
            .map_err(storage)?;
        Ok(records.into_iter().map(goal_loop_to_row).collect())
    }

    async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &Judgement,
        acceptance_met: bool,
    ) -> Result<GoalState> {
        self.core
            .record_goal_turn_for_owner(
                goal_id,
                &self.owner_id,
                turn,
                run_id,
                judgement,
                acceptance_met,
            )
            .await
            .map_err(storage)
    }

    async fn list_goal_turns(&self, goal_id: &str) -> Result<Vec<GoalLoopTurn>> {
        let records: Vec<GoalLoopTurnRecord> = self
            .core
            .list_goal_turns_for_owner(goal_id, &self.owner_id)
            .await
            .map_err(storage)?;
        Ok(records.into_iter().map(goal_turn_to_row).collect())
    }
}