//! Durable repair attempts and operator handoffs stored in native SurrealDB tables.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    repair::{
        RepairAttempt, HANDOFF_OPEN, HANDOFF_RESOLVED, OUTCOME_ERROR, OUTCOME_FAILED,
        OUTCOME_PASSED,
    },
    RepairHandoff, RepairRepository,
};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct AttemptRecord {
    record_id: String,
    loop_id: String,
    iteration: i64,
    command: String,
    outcome: String,
    failure_class: Option<String>,
    detail: String,
    created_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct HandoffRecord {
    record_id: String,
    loop_id: String,
    reason: String,
    summary: String,
    attempts: i64,
    state: String,
    owner_id: Option<String>,
    created_at: String,
    resolved_at: Option<String>,
    resolution: Option<String>,
}

#[derive(Clone)]
pub struct SurrealRepairRepository {
    engine: SurrealEngine,
}

impl SurrealRepairRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn attempt(row: AttemptRecord) -> RepairAttempt {
        RepairAttempt {
            id: row.record_id,
            loop_id: row.loop_id,
            iteration: row.iteration,
            command: row.command,
            outcome: row.outcome,
            failure_class: row.failure_class,
            detail: row.detail,
            created_at: row.created_at,
        }
    }
    fn handoff(row: HandoffRecord) -> RepairHandoff {
        RepairHandoff {
            id: row.record_id,
            loop_id: row.loop_id,
            reason: row.reason,
            summary: row.summary,
            attempts: row.attempts,
            state: row.state,
            owner_id: row.owner_id,
            created_at: row.created_at,
            resolved_at: row.resolved_at,
            resolution: row.resolution,
        }
    }
}

#[async_trait]
impl RepairRepository for SurrealRepairRepository {
    async fn record_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> Result<RepairAttempt> {
        if loop_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a repair attempt needs a loop".into(),
            ));
        }
        if iteration < 1 {
            return Err(PhoenixError::Invalid(
                "a repair attempt is numbered from one".into(),
            ));
        }
        if !matches!(outcome, OUTCOME_PASSED | OUTCOME_FAILED | OUTCOME_ERROR) {
            return Err(PhoenixError::Invalid(
                "a repair attempt outcome must be `passed`, `failed` or `error`".into(),
            ));
        }
        let row = AttemptRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            loop_id: loop_id.trim().into(),
            iteration,
            command: command.into(),
            outcome: outcome.into(),
            failure_class: failure_class.map(str::to_owned),
            detail: detail.into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let _: Option<AttemptRecord> = self
            .engine
            .db()
            .create(RecordId::new("repair_attempt", row.record_id.clone()))
            .content(row.clone())
            .await
            .map_err(Self::storage)?;
        Ok(Self::attempt(row))
    }

    async fn list_attempts(&self, loop_id: &str, limit: usize) -> Result<Vec<RepairAttempt>> {
        let rows: Vec<AttemptRecord> = self.engine.query_with(
            "SELECT * FROM repair_attempt WHERE loop_id = $loop_id ORDER BY iteration ASC LIMIT $limit;",
            vec![("loop_id", value(loop_id.trim().to_owned())), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::attempt).collect())
    }

    async fn open_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> Result<RepairHandoff> {
        if loop_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a handoff needs a loop".into()));
        }
        if reason.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a handoff needs a reason: without one nobody can tell what to do with it".into(),
            ));
        }
        let row = HandoffRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            loop_id: loop_id.trim().into(),
            reason: reason.trim().into(),
            summary: summary.into(),
            attempts,
            state: HANDOFF_OPEN.into(),
            owner_id: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            resolved_at: None,
            resolution: None,
        };
        let _: Option<HandoffRecord> = self
            .engine
            .db()
            .create(RecordId::new("repair_handoff", row.record_id.clone()))
            .content(row.clone())
            .await
            .map_err(Self::storage)?;
        Ok(Self::handoff(row))
    }

    async fn list_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RepairHandoff>> {
        let rows: Vec<HandoffRecord> = self.engine.query_with(
            "SELECT * FROM repair_handoff WHERE $state = NONE OR state = $state ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("state", crate::engine::optional(state_filter.map(str::to_owned))), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::handoff).collect())
    }

    async fn resolve_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> Result<Option<RepairHandoff>> {
        if resolution.trim().is_empty() {
            return Err(PhoenixError::Invalid("a handoff needs a resolution: closing it without saying what was done hides the work".into()));
        }
        let rows: Vec<HandoffRecord> = self.engine.query_with(
            "UPDATE repair_handoff SET state = $resolved, owner_id = $owner, resolution = $resolution, resolved_at = $now WHERE record_id = $id AND state = $open RETURN AFTER;",
            vec![("resolved", value(HANDOFF_RESOLVED.to_owned())), ("open", value(HANDOFF_OPEN.to_owned())),
                ("owner", value(owner_id.trim().to_owned())), ("resolution", value(resolution.trim().to_owned())),
                ("now", value(chrono::Utc::now().to_rfc3339())), ("id", value(id.trim().to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::handoff))
    }
}
