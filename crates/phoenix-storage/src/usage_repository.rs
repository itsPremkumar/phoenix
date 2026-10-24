//! Backend-neutral provider-usage accounting.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::Result;
use std::sync::Arc;

use crate::usage::{DailyUsageRow, ModelUsageRow, SessionUsageRow};
use crate::{Store, UsageRecord, UsageTotals};

/// The grouped data required by the local usage dashboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageDashboardData {
    pub by_model: Vec<ModelUsageRow>,
    pub by_day: Vec<DailyUsageRow>,
    pub sessions: Vec<SessionUsageRow>,
}

/// Persist provider observations and read their aggregates.
///
/// Implementations must make the observation row and the owning run's aggregate
/// update one transaction, so a crash cannot leave a model call counted in one place
/// and missing from the other.
#[async_trait]
pub trait UsageRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn UsageRepository>;

    async fn apply_provider_usage(&self, record: &UsageRecord, steps: u64) -> Result<()>;
    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> Result<Vec<UsageRecord>>;
    async fn usage_totals(&self, run_id: Option<String>) -> Result<UsageTotals>;
    async fn dashboard(
        &self,
        since: Option<DateTime<Utc>>,
        session_limit: usize,
    ) -> Result<UsageDashboardData>;
}

#[async_trait]
impl UsageRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn UsageRepository> {
        Arc::new(self.clone())
    }

    async fn apply_provider_usage(&self, record: &UsageRecord, steps: u64) -> Result<()> {
        Store::apply_provider_usage(self, record, steps).await
    }

    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> Result<Vec<UsageRecord>> {
        Store::list_usage_records(self, run_id, limit).await
    }

    async fn usage_totals(&self, run_id: Option<String>) -> Result<UsageTotals> {
        Store::usage_totals(self, run_id).await
    }

    async fn dashboard(
        &self,
        since: Option<DateTime<Utc>>,
        session_limit: usize,
    ) -> Result<UsageDashboardData> {
        Ok(UsageDashboardData {
            by_model: Store::usage_by_model(self, since).await?,
            by_day: Store::usage_by_day(self, since).await?,
            sessions: Store::session_usage(self, since, session_limit).await?,
        })
    }
}
