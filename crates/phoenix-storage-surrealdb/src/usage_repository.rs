//! Phoenix provider-usage contract backed by SurrealDB.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{UsageRecord, UsageRepository, UsageTotals};
use std::sync::Arc;

use crate::{SurrealCoreStore, UsageRecordRow};

#[derive(Clone)]
pub struct SurrealUsageRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealUsageRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn usage_row(row: UsageRecordRow) -> UsageRecord {
        UsageRecord {
            id: row.record_id,
            ts: row.created_at.to_string(),
            provider: row.provider,
            model: row.model,
            run_id: row.run_id,
            input_tokens: row.tokens_in,
            output_tokens: row.tokens_out,
            cached: row.cached,
            reasoning: row.reasoning,
            cost_micros: row.cost_micros,
            latency_ms: row.latency_ms,
            ok: row.ok,
            error_kind: row.error_kind,
        }
    }
}

#[async_trait]
impl UsageRepository for SurrealUsageRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn UsageRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn apply_provider_usage(&self, record: &UsageRecord, steps: u64) -> Result<()> {
        self.core
            .apply_provider_usage_for_owner(&self.owner_id, record, steps)
            .await
            .map_err(Self::storage_error)
    }

    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> Result<Vec<UsageRecord>> {
        self.core
            .list_usage_records_for_owner(&self.owner_id, run_id.as_deref(), limit)
            .await
            .map(|rows| rows.into_iter().map(Self::usage_row).collect())
            .map_err(Self::storage_error)
    }

    async fn usage_totals(&self, run_id: Option<String>) -> Result<UsageTotals> {
        let totals = self
            .core
            .usage_totals_for_owner(&self.owner_id, run_id.as_deref())
            .await
            .map_err(Self::storage_error)?;
        Ok(UsageTotals {
            requests: totals.requests.unwrap_or(0),
            failures: totals.failures.unwrap_or(0),
            input_tokens: totals.input_tokens.unwrap_or(0),
            output_tokens: totals.output_tokens.unwrap_or(0),
            cached_input_tokens: totals.cached_input_tokens.unwrap_or(0),
            reasoning_output_tokens: totals.reasoning_output_tokens.unwrap_or(0),
            cost_micros: totals.cost_micros.unwrap_or(0),
        })
    }
}
