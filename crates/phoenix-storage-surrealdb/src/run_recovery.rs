//! SurrealDB adapter for persistent run recovery.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::run_recovery::{
    is_valid_resolution, validate_ambiguous, validate_checkpoint, AmbiguousOutcome,
    RecoveryStatus, RunRecovery, RunRecoveryRepository,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct RunRecoveryRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    checkpoint_id: Option<String>,
    status: String,
    ambiguous: i64,
    reconciled: i64,
    note: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct AmbiguousOutcomeRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    tool: String,
    call_id: String,
    observed: String,
    resolution: String,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealRunRecoveryRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealRunRecoveryRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: RunRecoveryRecord) -> RunRecovery {
        RunRecovery {
            record_id: record.record_id,
            run_id: record.run_id,
            checkpoint_id: record.checkpoint_id,
            status: record.status,
            ambiguous: record.ambiguous,
            reconciled: record.reconciled,
            note: record.note,
            created_at: record.created_at.to_string(),
        }
    }

    fn ambiguous_row(record: AmbiguousOutcomeRecord) -> AmbiguousOutcome {
        AmbiguousOutcome {
            record_id: record.record_id,
            run_id: record.run_id,
            tool: record.tool,
            call_id: record.call_id,
            observed: record.observed,
            resolution: record.resolution,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl RunRecoveryRepository for SurrealRunRecoveryRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRecoveryRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn begin(
        &self,
        run_id: &str,
        checkpoint_id: Option<&str>,
    ) -> Result<RunRecovery> {
        validate_checkpoint(checkpoint_id)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<RunRecoveryRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('run_recovery', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    run_id: $run,
                    checkpoint_id: $checkpoint,
                    status: 'pending',
                    ambiguous: 0,
                    reconciled: 0,
                    note: NONE,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("run", value(run_id.to_owned())),
                    ("checkpoint", optional(checkpoint_id.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("recovery begin returned no record".into()))
    }

    async fn set_status(
        &self,
        recovery_id: &str,
        status: RecoveryStatus,
        note: Option<&str>,
    ) -> Result<RunRecovery> {
        let updated: Vec<RunRecoveryRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('run_recovery', $id) SET status = $status, note = $note RETURN AFTER;",
                vec![
                    ("id", value(recovery_id.to_owned())),
                    ("status", value(status.as_str().to_owned())),
                    ("note", optional(note.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("set_status returned no record".into()))
    }

    async fn record_ambiguous(
        &self,
        run_id: &str,
        tool: &str,
        call_id: &str,
        observed: &str,
    ) -> Result<AmbiguousOutcome> {
        validate_ambiguous(run_id, tool, call_id)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<AmbiguousOutcomeRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('ambiguous_outcome', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    run_id: $run,
                    tool: $tool,
                    call_id: $call,
                    observed: $observed,
                    resolution: 'pending',
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("run", value(run_id.to_owned())),
                    ("tool", value(tool.to_owned())),
                    ("call", value(call_id.to_owned())),
                    ("observed", value(observed.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::ambiguous_row)
            .ok_or_else(|| PhoenixError::Storage("record_ambiguous returned no record".into()))
    }

    async fn resolve_ambiguous(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> Result<AmbiguousOutcome> {
        if !is_valid_resolution(resolution) {
            return Err(PhoenixError::Invalid(format!(
                "invalid resolution {resolution:?}"
            )));
        }
        let updated: Vec<AmbiguousOutcomeRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('ambiguous_outcome', $id) SET resolution = $resolution RETURN AFTER;",
                vec![
                    ("id", value(outcome_id.to_owned())),
                    ("resolution", value(resolution.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::ambiguous_row)
            .ok_or_else(|| PhoenixError::Storage("resolve_ambiguous returned no record".into()))
    }

    async fn latest(&self, run_id: &str) -> Result<Option<RunRecovery>> {
        let rows: Vec<RunRecoveryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM run_recovery WHERE owner_id = $owner AND run_id = $run ORDER BY created_at DESC LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("run", value(run_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn pending_ambiguous(&self, run_id: &str) -> Result<Vec<AmbiguousOutcome>> {
        let rows: Vec<AmbiguousOutcomeRecord> = self
            .engine
            .query_with(
                "SELECT * FROM ambiguous_outcome WHERE owner_id = $owner AND run_id = $run AND resolution = 'pending' ORDER BY created_at ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("run", value(run_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::ambiguous_row).collect())
    }
}
