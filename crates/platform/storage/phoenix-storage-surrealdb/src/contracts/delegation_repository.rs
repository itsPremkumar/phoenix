//! Delegated execution records and the explicitly disabled delegation adapter.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationStatus {
    Dispatched,
    Completed,
    Failed,
    Refused,
}

impl DelegationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DelegationStatus::Dispatched => "dispatched",
            DelegationStatus::Completed => "completed",
            DelegationStatus::Failed => "failed",
            DelegationStatus::Refused => "refused",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "dispatched" => DelegationStatus::Dispatched,
            "completed" => DelegationStatus::Completed,
            "failed" => DelegationStatus::Failed,
            "refused" => DelegationStatus::Refused,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegationRecord {
    #[serde(default)]
    pub id: Option<String>,
    pub run_id: String,
    pub thread_id: String,
    #[serde(default)]
    pub child_run_id: Option<String>,
    pub backend: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub service_tier: Option<String>,
    #[serde(default)]
    pub fallback_providers: Vec<String>,
    pub task: String,
    pub status: DelegationStatus,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[async_trait]
pub trait DelegationRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn DelegationRepository>;
    async fn record_delegation(&self, record: &DelegationRecord) -> Result<String>;
    async fn update_delegation(
        &self,
        id: &str,
        status: DelegationStatus,
        error: Option<&str>,
        duration_ms: u64,
    ) -> Result<()>;
    async fn list_delegations(&self, run_id: &str) -> Result<Vec<DelegationRecord>>;
    async fn list_thread_delegations(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<DelegationRecord>>;
}

pub struct NoDelegationRepository;

#[async_trait]
impl DelegationRepository for NoDelegationRepository {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn DelegationRepository> {
        Arc::new(NoDelegationRepository)
    }
    async fn record_delegation(&self, _record: &DelegationRecord) -> Result<String> {
        Err(PhoenixError::Storage(
            "no delegation repository is configured".into(),
        ))
    }
    async fn update_delegation(
        &self,
        _id: &str,
        _status: DelegationStatus,
        _error: Option<&str>,
        _duration_ms: u64,
    ) -> Result<()> {
        Err(PhoenixError::Storage(
            "no delegation repository is configured".into(),
        ))
    }
    async fn list_delegations(&self, _run_id: &str) -> Result<Vec<DelegationRecord>> {
        Err(PhoenixError::Unavailable(
            "no delegation repository is configured".into(),
        ))
    }
    async fn list_thread_delegations(
        &self,
        _thread_id: &str,
        _limit: usize,
    ) -> Result<Vec<DelegationRecord>> {
        Err(PhoenixError::Unavailable(
            "no delegation repository is configured".into(),
        ))
    }
}
