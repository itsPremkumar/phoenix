//! Phoenix tool-invocation ledger backed by SurrealDB.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId};
use phoenix_storage::{
    ToolEffectReconciliation, ToolInvocationRow, ToolInvocationStatus, ToolLedgerRepository,
};
use std::sync::Arc;
use surrealdb::types::RecordIdKey;

use crate::{SurrealCoreStore, ToolEffectReconciliationRecord, ToolInvocationRecord};

#[derive(Clone)]
pub struct SurrealToolLedgerRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealToolLedgerRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn key(key: &RecordIdKey) -> String {
        match key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            _ => serde_json::to_string(key).unwrap_or_default(),
        }
    }

    fn invocation_row(invocation: ToolInvocationRecord) -> ToolInvocationRow {
        ToolInvocationRow {
            id: invocation.record_id,
            run_id: Self::key(&invocation.run_id.key),
            call_id: invocation.call_id,
            tool: invocation.tool_name,
            args_digest: invocation.args_digest,
            retry_safe: invocation.retry_safe,
            status: ToolInvocationStatus::parse(&invocation.status)
                .unwrap_or(ToolInvocationStatus::Pending),
            started_at: invocation.started_at.to_string(),
            finished_at: invocation.finished_at.map(|time| time.to_string()),
        }
    }

    fn reconciliation_row(
        record: ToolEffectReconciliationRecord,
    ) -> Result<ToolEffectReconciliation> {
        Ok(ToolEffectReconciliation {
            id: record.record_id,
            run_id: Self::key(&record.run_id.key),
            call_id: record.call_id,
            disposition: record.disposition,
            reviewer: record.reviewer,
            reason: record.reason,
            evidence: serde_json::from_str(&record.evidence_json)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?,
            created_at: record.created_at.to_string(),
        })
    }
}

#[async_trait]
impl ToolLedgerRepository for SurrealToolLedgerRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ToolLedgerRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn begin_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> Result<String> {
        self.core
            .begin_tool_invocation_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                call_id,
                tool,
                args_digest,
                retry_safe,
            )
            .await
            .map_err(Self::storage_error)
    }

    async fn finish_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        status: ToolInvocationStatus,
    ) -> Result<()> {
        if !status.is_terminal() {
            return Err(PhoenixError::Invalid(
                "tool invocation finish requires a terminal status".into(),
            ));
        }
        self.core
            .finish_tool_invocation_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                call_id,
                status.as_str(),
            )
            .await
            .map_err(Self::storage_error)
    }

    async fn find_indeterminate_invocation(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        self.core
            .indeterminate_tool_invocation_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                tool,
                args_digest,
            )
            .await
            .map(|row| row.map(Self::invocation_row))
            .map_err(Self::storage_error)
    }

    async fn latest_invocation_for_digest(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        self.core
            .latest_tool_invocation_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                tool,
                args_digest,
            )
            .await
            .map(|row| row.map(Self::invocation_row))
            .map_err(Self::storage_error)
    }

    async fn mark_pending_tool_invocations_indeterminate(&self) -> Result<usize> {
        self.core
            .mark_pending_tool_invocations_indeterminate_for_owner(&self.owner_id)
            .await
            .map_err(Self::storage_error)
    }

    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: RunId,
    ) -> Result<usize> {
        self.core
            .mark_pending_tool_invocations_indeterminate_for_run(
                &run_id.to_string(),
                &self.owner_id,
            )
            .await
            .map_err(Self::storage_error)
    }

    async fn list_tool_invocations(&self, run_id: RunId) -> Result<Vec<ToolInvocationRow>> {
        self.core
            .list_tool_invocations_for_owner(&run_id.to_string(), &self.owner_id)
            .await
            .map(|rows| rows.into_iter().map(Self::invocation_row).collect())
            .map_err(Self::storage_error)
    }

    async fn reconcile_indeterminate_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<ToolEffectReconciliation> {
        self.core
            .reconcile_indeterminate_tool_invocation_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                call_id,
                disposition,
                reviewer,
                reason,
                evidence,
            )
            .await
            .map(Self::reconciliation_row)
            .map_err(Self::storage_error)?
    }

    async fn list_tool_effect_reconciliations(
        &self,
        run_id: RunId,
        call_id: &str,
    ) -> Result<Vec<ToolEffectReconciliation>> {
        self.core
            .list_tool_effect_reconciliations_for_owner(
                &run_id.to_string(),
                &self.owner_id,
                call_id,
            )
            .await
            .map_err(Self::storage_error)?
            .into_iter()
            .map(Self::reconciliation_row)
            .collect()
    }
}
