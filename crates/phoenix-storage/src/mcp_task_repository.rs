//! Durable handles for ordinary MCP submit/status/cancel task tools.
//!
//! MCP task handles are distinct from Phoenix's leased task graph: they refer to work
//! running in an external server, so this repository tracks remote lifecycle and bounded
//! result data without pretending Phoenix owns or executes that work.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

/// Owner-scoped record for one task accepted by an ordinary MCP tool.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpTaskRow {
    pub id: String,
    pub thread_id: String,
    pub server_id: String,
    pub driver_name: String,
    pub remote_task_id: String,
    pub task_name: String,
    pub status: String,
    pub poll_tool: String,
    pub cancel_tool: Option<String>,
    pub result_json: Option<String>,
    pub result_preview: Option<String>,
    pub result_truncated: bool,
    pub result_artifact_json: Option<String>,
    pub input_required_json: Option<String>,
    pub driver_data_json: String,
    pub error: Option<String>,
    pub cancel_requested: bool,
    pub last_polled_at: Option<String>,
    pub last_poll_error: Option<String>,
    pub poll_attempt_count: u32,
    pub consecutive_poll_error_count: u32,
    pub next_poll_at: Option<String>,
    pub cancel_attempt_count: u32,
    pub last_cancel_error: Option<String>,
    pub next_cancel_at: Option<String>,
    pub notification_status: String,
    pub notification_error: Option<String>,
    pub notification_attempt_count: u32,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl McpTaskRow {
    /// Validate values before they enter durable storage or an API response.
    pub fn validate(&self) -> Result<()> {
        for (field, value, max) in [
            ("task id", self.id.as_str(), 128),
            ("thread id", self.thread_id.as_str(), 128),
            ("MCP server id", self.server_id.as_str(), 128),
            ("MCP driver name", self.driver_name.as_str(), 128),
            ("remote task id", self.remote_task_id.as_str(), 512),
            ("task name", self.task_name.as_str(), 256),
            ("task status", self.status.as_str(), 64),
            ("poll tool", self.poll_tool.as_str(), 256),
        ] {
            if value.trim().is_empty() || value.len() > max {
                return Err(PhoenixError::Invalid(format!("invalid MCP {field}")));
            }
        }
        if !matches!(
            self.status.as_str(),
            "submitted" | "working" | "input_required" | "completed" | "failed" | "cancelled"
        ) {
            return Err(PhoenixError::Invalid("unsupported MCP task status".into()));
        }
        if self
            .cancel_tool
            .as_ref()
            .is_some_and(|value| value.trim().is_empty() || value.len() > 256)
            || self
                .result_json
                .as_ref()
                .is_some_and(|value| value.len() > 1_048_576)
            || self
                .result_artifact_json
                .as_ref()
                .is_some_and(|value| value.len() > 65_536)
            || self
                .input_required_json
                .as_ref()
                .is_some_and(|value| value.len() > 65_536)
            || self.driver_data_json.len() > 65_536
            || self.error.as_ref().is_some_and(|value| value.len() > 4_096)
            || self
                .last_poll_error
                .as_ref()
                .is_some_and(|value| value.len() > 4_000)
            || self
                .last_cancel_error
                .as_ref()
                .is_some_and(|value| value.len() > 4_000)
            || self
                .notification_error
                .as_ref()
                .is_some_and(|value| value.len() > 4_000)
        {
            return Err(PhoenixError::Invalid(
                "MCP task payload exceeds its allowed size".into(),
            ));
        }
        Ok(())
    }
}

/// Durable owner-scoped persistence for MCP task polling and cancellation.
#[async_trait]
pub trait McpTaskRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn McpTaskRepository>;

    async fn insert(&self, task: &McpTaskRow) -> Result<()>;
    async fn get(&self, thread_id: &str, task_id: &str) -> Result<Option<McpTaskRow>>;
    async fn list(&self, thread_id: &str, limit: usize) -> Result<Vec<McpTaskRow>>;
    async fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> Result<bool>;
    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> Result<bool>;
    async fn list_pollable(&self, limit: usize) -> Result<Vec<McpTaskRow>>;

    /// Atomically claim due task rows for one poller. The lease owner fences updates.
    async fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> Result<Vec<McpTaskRow>>;

    /// Commit a remote status only while the caller still owns an unexpired lease.
    async fn apply_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        result_preview: Option<&str>,
        result_truncated: bool,
        result_artifact_json: Option<&str>,
        input_required_json: Option<&str>,
        error: Option<&str>,
        next_poll_at: Option<&str>,
        polled_at: &str,
    ) -> Result<bool>;

    /// Release a poll lease after a retryable driver/storage error.
    async fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> Result<bool>;

    /// Atomically claim remote cancellation requests for the worker.
    async fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> Result<Vec<McpTaskRow>>;

    /// Commit a terminal remote cancellation response under its lease.
    async fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> Result<bool>;

    /// Defer a failed remote cancellation with a bounded retry error.
    async fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> Result<bool>;
}

/// This store has no MCP task persistence. Fail explicitly rather than moving the data
/// into a different table or local fallback.
#[async_trait]
impl McpTaskRepository for crate::Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn McpTaskRepository> {
        Arc::new(self.clone())
    }

    async fn insert(&self, _task: &McpTaskRow) -> Result<()> {
        _task.validate()?;
        Err(Self::unsupported())
    }

    async fn get(&self, _thread_id: &str, _task_id: &str) -> Result<Option<McpTaskRow>> {
        Err(Self::unsupported())
    }

    async fn list(&self, _thread_id: &str, _limit: usize) -> Result<Vec<McpTaskRow>> {
        Err(Self::unsupported())
    }

    async fn update_status(
        &self,
        _thread_id: &str,
        _task_id: &str,
        _status: &str,
        _result_json: Option<&str>,
        _error: Option<&str>,
    ) -> Result<bool> {
        Err(Self::unsupported())
    }

    async fn request_cancel(&self, _thread_id: &str, _task_id: &str) -> Result<bool> {
        Err(Self::unsupported())
    }

    async fn list_pollable(&self, _limit: usize) -> Result<Vec<McpTaskRow>> {
        Err(Self::unsupported())
    }

    async fn claim_due_tasks(
        &self,
        _now: &str,
        _lease_owner: &str,
        _lease_expires_at: &str,
        _limit: usize,
    ) -> Result<Vec<McpTaskRow>> {
        Err(Self::unsupported())
    }

    async fn apply_snapshot(
        &self,
        _task_id: &str,
        _lease_owner: &str,
        _status: &str,
        _result_json: Option<&str>,
        _result_preview: Option<&str>,
        _result_truncated: bool,
        _result_artifact_json: Option<&str>,
        _input_required_json: Option<&str>,
        _error: Option<&str>,
        _next_poll_at: Option<&str>,
        _polled_at: &str,
    ) -> Result<bool> {
        Err(Self::unsupported())
    }

    async fn release_claim(
        &self,
        _task_id: &str,
        _lease_owner: &str,
        _next_poll_at: &str,
        _error: &str,
    ) -> Result<bool> {
        Err(Self::unsupported())
    }

    async fn claim_cancel_requests(
        &self,
        _now: &str,
        _lease_owner: &str,
        _lease_expires_at: &str,
        _limit: usize,
    ) -> Result<Vec<McpTaskRow>> {
        Err(Self::unsupported())
    }

    async fn apply_cancel_snapshot(
        &self,
        _task_id: &str,
        _lease_owner: &str,
        _status: &str,
        _result_json: Option<&str>,
        _error: Option<&str>,
        _completed_at: &str,
    ) -> Result<bool> {
        Err(Self::unsupported())
    }

    async fn release_cancel_claim(
        &self,
        _task_id: &str,
        _lease_owner: &str,
        _next_cancel_at: &str,
        _error: &str,
    ) -> Result<bool> {
        Err(Self::unsupported())
    }
}

impl crate::Store {
    fn unsupported() -> PhoenixError {
        PhoenixError::Storage("MCP task persistence requires the SurrealDB repository".into())
    }
}
