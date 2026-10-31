//! Owner-scoped provider usage attribution and measured dashboard repository contract.

use crate::usage::{DailyUsageRow, ModelUsageRow, SessionUsageRow};
use crate::{UsageRecord, UsageTotals};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::Result;
use std::sync::Arc;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageDashboardData {
    pub by_model: Vec<ModelUsageRow>,
    pub by_day: Vec<DailyUsageRow>,
    pub sessions: Vec<SessionUsageRow>,
}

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
