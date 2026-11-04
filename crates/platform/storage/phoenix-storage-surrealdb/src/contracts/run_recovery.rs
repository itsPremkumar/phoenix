//! Owner-scoped interrupted-run reconciliation and ambiguous outcome contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RecoveryStatus {
    Pending,
    Restoring,
    Ready,
    Failed,
}

impl RecoveryStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Restoring => "restoring",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
    pub fn from_str(value: &str) -> Self {
        match value {
            "restoring" => Self::Restoring,
            "ready" => Self::Ready,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecovery {
    pub record_id: String,
    pub run_id: String,
    pub checkpoint_id: Option<String>,
    pub status: String,
    pub ambiguous: i64,
    pub reconciled: i64,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmbiguousOutcome {
    pub record_id: String,
    pub run_id: String,
    pub tool: String,
    pub call_id: String,
    pub observed: String,
    pub resolution: String,
    pub created_at: String,
}

#[async_trait]
pub trait RunRecoveryRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRecoveryRepository>;
    async fn begin(&self, run_id: &str, checkpoint_id: Option<&str>) -> Result<RunRecovery>;
    async fn set_status(
        &self,
        recovery_id: &str,
        status: RecoveryStatus,
        note: Option<&str>,
    ) -> Result<RunRecovery>;
    async fn record_ambiguous(
        &self,
        run_id: &str,
        tool: &str,
        call_id: &str,
        observed: &str,
    ) -> Result<AmbiguousOutcome>;
    async fn resolve_ambiguous(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> Result<AmbiguousOutcome>;
    async fn latest(&self, run_id: &str) -> Result<Option<RunRecovery>>;
    async fn pending_ambiguous(&self, run_id: &str) -> Result<Vec<AmbiguousOutcome>>;
}

pub fn validate_checkpoint(checkpoint_id: Option<&str>) -> Result<()> {
    if let Some(id) = checkpoint_id {
        if id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "checkpoint id must be non-empty when provided".into(),
            ));
        }
    }
    Ok(())
}

pub fn is_valid_resolution(resolution: &str) -> bool {
    matches!(resolution, "applied" | "discarded")
}

pub fn remaining_ambiguous(reconciled: i64, total: i64) -> i64 {
    (total - reconciled).max(0)
}

pub fn validate_ambiguous(run_id: &str, tool: &str, call_id: &str) -> Result<()> {
    if run_id.trim().is_empty() || tool.trim().is_empty() || call_id.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "ambiguous outcome requires run_id, tool and call_id".into(),
        ));
    }
    Ok(())
}
