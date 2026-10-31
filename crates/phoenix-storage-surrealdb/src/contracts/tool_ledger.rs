//! Owner-scoped tool invocation accounting and uncertain-effect reconciliation contract.

use async_trait::async_trait;
use phoenix_core::ids::RunId;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolInvocationStatus {
    Pending,
    Completed,
    Failed,
    Denied,
    Aborted,
    Indeterminate,
}

impl ToolInvocationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::Aborted => "aborted",
            Self::Indeterminate => "indeterminate",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "denied" => Self::Denied,
            "aborted" => Self::Aborted,
            "indeterminate" => Self::Indeterminate,
            _ => return None,
        })
    }
    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInvocationRow {
    pub id: String,
    pub run_id: String,
    pub call_id: String,
    pub tool: String,
    pub args_digest: String,
    pub retry_safe: bool,
    pub status: ToolInvocationStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolEffectReconciliation {
    pub id: String,
    pub run_id: String,
    pub call_id: String,
    pub disposition: String,
    pub reviewer: String,
    pub reason: String,
    pub evidence: serde_json::Value,
    pub created_at: String,
}

pub fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(object) => {
            let sorted: BTreeMap<&String, &serde_json::Value> = object.iter().collect();
            let mut out = String::from("{");
            for (index, (key, item)) in sorted.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                out.push_str(&canonical_json(item));
            }
            out.push('}');
            out
        }
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".into()),
    }
}

pub fn args_digest(arguments: &serde_json::Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_json(arguments).as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[async_trait]
pub trait ToolLedgerRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ToolLedgerRepository>;
    async fn begin_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> Result<String>;
    async fn finish_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        status: ToolInvocationStatus,
    ) -> Result<()>;
    async fn find_indeterminate_invocation(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>>;
    async fn latest_invocation_for_digest(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>>;
    async fn mark_pending_tool_invocations_indeterminate(&self) -> Result<usize>;
    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: RunId,
    ) -> Result<usize>;
    async fn list_tool_invocations(&self, run_id: RunId) -> Result<Vec<ToolInvocationRow>>;
    async fn reconcile_indeterminate_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<ToolEffectReconciliation>;
    async fn list_tool_effect_reconciliations(
        &self,
        run_id: RunId,
        call_id: &str,
    ) -> Result<Vec<ToolEffectReconciliation>>;
}
