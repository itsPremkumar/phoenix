//! Backend-neutral provider-usage accounting.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{Store, UsageRecord, UsageTotals};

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
}
