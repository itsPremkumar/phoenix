//! SurrealDB persistence for remote ordinary-MCP task handles.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{McpTaskRepository, McpTaskRow};
use std::sync::Arc;
use surrealdb::types::SurrealValue;

use crate::{SurrealEngine, engine::value};

#[derive(Debug, Clone, SurrealValue)]
struct McpTaskRecord {
    record_id: String,
    owner_id: String,
    thread_id: String,
    server_id: String,
    driver_name: String,
    remote_task_id: String,
    task_name: String,
    status: String,
    poll_tool: String,
    cancel_tool: Option<String>,
    result_json: Option<String>,
    result_preview: Option<String>,
    result_truncated: bool,
    result_artifact_json: Option<String>,
    input_required_json: Option<String>,
    driver_data_json: String,
    error: Option<String>,
    cancel_requested: bool,
    last_polled_at: Option<String>,
    last_poll_error: Option<String>,
    poll_attempt_count: i64,
    consecutive_poll_error_count: i64,
    next_poll_at: Option<String>,
    cancel_attempt_count: i64,
    last_cancel_error: Option<String>,
    next_cancel_at: Option<String>,
    notification_status: String,
    notification_error: Option<String>,
    notification_attempt_count: i64,
    lease_owner: Option<String>,
    lease_expires_at: Option<String>,
    completed_at: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Clone)]
pub struct SurrealMcpTaskRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealMcpTaskRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: McpTaskRecord) -> McpTaskRow {
        McpTaskRow {
            id: record.record_id,
            thread_id: record.thread_id,
            server_id: record.server_id,
            driver_name: record.driver_name,
            remote_task_id: record.remote_task_id,
            task_name: record.task_name,
            status: record.status,
            poll_tool: record.poll_tool,
            cancel_tool: record.cancel_tool,
            result_json: record.result_json,
            result_preview: record.result_preview,
            result_truncated: record.result_truncated,
            result_artifact_json: record.result_artifact_json,
            input_required_json: record.input_required_json,
            driver_data_json: record.driver_data_json,
            error: record.error,
            cancel_requested: record.cancel_requested,
            last_polled_at: record.last_polled_at,
            last_poll_error: record.last_poll_error,
            poll_attempt_count: record.poll_attempt_count.max(0) as u32,
            consecutive_poll_error_count: record.consecutive_poll_error_count.max(0) as u32,
            next_poll_at: record.next_poll_at,
            cancel_attempt_count: record.cancel_attempt_count.max(0) as u32,
            last_cancel_error: record.last_cancel_error,
            next_cancel_at: record.next_cancel_at,
            notification_status: record.notification_status,
            notification_error: record.notification_error,
            notification_attempt_count: record.notification_attempt_count.max(0) as u32,
            lease_owner: record.lease_owner,
            lease_expires_at: record.lease_expires_at,
            completed_at: record.completed_at,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

#[async_trait]
impl McpTaskRepository for SurrealMcpTaskRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn McpTaskRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn insert(&self, task: &McpTaskRow) -> Result<()> {
        task.validate()?;
        let record = McpTaskRecord {
            record_id: task.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: task.thread_id.clone(),
            server_id: task.server_id.clone(),
            driver_name: task.driver_name.clone(),
            remote_task_id: task.remote_task_id.clone(),
            task_name: task.task_name.clone(),
            status: task.status.clone(),
            poll_tool: task.poll_tool.clone(),
            cancel_tool: task.cancel_tool.clone(),
            result_json: task.result_json.clone(),
            result_preview: task.result_preview.clone(),
            result_truncated: task.result_truncated,
            result_artifact_json: task.result_artifact_json.clone(),
            input_required_json: task.input_required_json.clone(),
            driver_data_json: task.driver_data_json.clone(),
            error: task.error.clone(),
            cancel_requested: task.cancel_requested,
            last_polled_at: task.last_polled_at.clone(),
            last_poll_error: task.last_poll_error.clone(),
            poll_attempt_count: task.poll_attempt_count as i64,
            consecutive_poll_error_count: task.consecutive_poll_error_count as i64,
            next_poll_at: task.next_poll_at.clone(),
            cancel_attempt_count: task.cancel_attempt_count as i64,
            last_cancel_error: task.last_cancel_error.clone(),
            next_cancel_at: task.next_cancel_at.clone(),
            notification_status: task.notification_status.clone(),
            notification_error: task.notification_error.clone(),
            notification_attempt_count: task.notification_attempt_count as i64,
            lease_owner: task.lease_owner.clone(),
            lease_expires_at: task.lease_expires_at.clone(),
            completed_at: task.completed_at.clone(),
            created_at: task.created_at.clone(),
            updated_at: task.updated_at.clone(),
        };
        self.engine
            .query_with::<McpTaskRecord>(
                "CREATE type::thing('mcp_task', $record_id) CONTENT $record RETURN AFTER;",
                vec![
                    ("record_id", value(task.id.clone())),
                    ("record", value(record)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }

    async fn get(&self, thread_id: &str, task_id: &str) -> Result<Option<McpTaskRow>> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "SELECT * FROM mcp_task WHERE owner_id = $owner AND thread_id = $thread AND record_id = $id LIMIT 1;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("id", value(task_id.to_owned())),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn list(&self, thread_id: &str, limit: usize) -> Result<Vec<McpTaskRow>> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "SELECT * FROM mcp_task WHERE owner_id = $owner AND thread_id = $thread ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> Result<bool> {
        if status.trim().is_empty()
            || status.len() > 64
            || !matches!(
                status,
                "submitted" | "working" | "input_required" | "completed" | "failed" | "cancelled"
            )
            || result_json.is_some_and(|value| value.len() > 1_048_576)
            || error.is_some_and(|value| value.len() > 4_096)
        {
            return Err(PhoenixError::Invalid(
                "invalid or oversized MCP task status update".into(),
            ));
        }
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET status = $status, result_json = $result, error = $error, updated_at = string::from(time::now()) WHERE owner_id = $owner AND thread_id = $thread AND record_id = $id RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("id", value(task_id.to_owned())),
                ("status", value(status.to_owned())),
                ("result", value(result_json.map(str::to_owned))),
                ("error", value(error.map(str::to_owned))),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> Result<bool> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET cancel_requested = true, next_cancel_at = string::from(time::now()), lease_owner = NONE, lease_expires_at = NONE, updated_at = string::from(time::now()) WHERE owner_id = $owner AND thread_id = $thread AND record_id = $id AND cancel_requested = false AND status NOT IN ['completed', 'failed', 'cancelled'] RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("id", value(task_id.to_owned())),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_pollable(&self, limit: usize) -> Result<Vec<McpTaskRow>> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "SELECT * FROM mcp_task WHERE owner_id = $owner AND status IN ['submitted', 'working', 'input_required'] ORDER BY updated_at ASC, record_id ASC LIMIT $limit;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> Result<Vec<McpTaskRow>> {
        let owner_id = self.owner_id.clone();
        let now = now.to_owned();
        let lease_owner = lease_owner.to_owned();
        let lease_expires_at = lease_expires_at.to_owned();
        let limit = limit.clamp(1, 128) as i64;
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut selected = transaction
                        .query("SELECT * FROM mcp_task WHERE owner_id = $owner AND status IN ['submitted', 'working', 'input_required'] AND cancel_requested = false AND next_poll_at <= $now AND (lease_expires_at = NONE OR lease_expires_at <= $now) ORDER BY next_poll_at ASC, record_id ASC LIMIT $limit;")
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("now", value(now.clone())))
                        .bind(("limit", value(limit)))
                        .await.map_err(Self::storage_error)?
                        .check().map_err(Self::storage_error)?;
                    let records = selected.take::<Vec<McpTaskRecord>>(0).map_err(Self::storage_error)?;
                    let mut claimed = Vec::with_capacity(records.len());
                    for mut record in records {
                        record.lease_owner = Some(lease_owner.clone());
                        record.lease_expires_at = Some(lease_expires_at.clone());
                        record.poll_attempt_count = record.poll_attempt_count.saturating_add(1);
                        record.updated_at = now.clone();
                        let mut updated = transaction
                            .query("UPDATE mcp_task SET lease_owner = $lease_owner, lease_expires_at = $lease_expires_at, poll_attempt_count = $attempt, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND cancel_requested = false AND status IN ['submitted', 'working', 'input_required'] RETURN AFTER;")
                            .bind(("lease_owner", value(lease_owner.clone())))
                            .bind(("lease_expires_at", value(lease_expires_at.clone())))
                            .bind(("attempt", value(record.poll_attempt_count)))
                            .bind(("now", value(now.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .bind(("id", value(record.record_id.clone())))
                            .await.map_err(Self::storage_error)?
                            .check().map_err(Self::storage_error)?;
                        if let Some(row) = updated.take::<Vec<McpTaskRecord>>(0).map_err(Self::storage_error)?.into_iter().next() {
                            claimed.push(Self::row(row));
                        }
                    }
                    Ok(claimed)
                })
            })
            .await
            .map_err(Self::storage_error)
    }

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
    ) -> Result<bool> {
        if !matches!(status, "submitted" | "working" | "input_required" | "completed" | "failed" | "cancelled") {
            return Err(PhoenixError::Invalid("unsupported MCP task status".into()));
        }
        if result_json.is_some_and(|s| s.len() > 65_536)
            || result_preview.is_some_and(|s| s.len() > 8_000)
            || result_artifact_json.is_some_and(|s| s.len() > 65_536)
            || input_required_json.is_some_and(|s| s.len() > 65_536)
            || error.is_some_and(|s| s.len() > 4_000)
        {
            return Err(PhoenixError::Invalid("MCP task status payload exceeds its allowed size".into()));
        }
        let terminal = matches!(status, "completed" | "failed" | "cancelled");
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET status = $status, result_json = $result, result_preview = $preview, result_truncated = $truncated, result_artifact_json = $artifact, input_required_json = $input_required, error = $error, next_poll_at = $next_poll_at, last_polled_at = $polled_at, last_poll_error = NONE, consecutive_poll_error_count = 0, lease_owner = NONE, lease_expires_at = NONE, completed_at = $completed_at, updated_at = $polled_at WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= $polled_at AND cancel_requested = false RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("status", value(status.to_owned())),
                ("result", value(result_json.map(str::to_owned))),
                ("preview", value(result_preview.map(str::to_owned))),
                ("truncated", value(result_truncated)),
                ("artifact", value(result_artifact_json.map(str::to_owned))),
                ("input_required", value(input_required_json.map(str::to_owned))),
                ("error", value(error.map(str::to_owned))),
                ("next_poll_at", value(next_poll_at.map(str::to_owned))),
                ("polled_at", value(polled_at.to_owned())),
                ("completed_at", value(if terminal { Some(polled_at.to_owned()) } else { None })),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> Result<bool> {
        let bounded = error.chars().take(4_000).collect::<String>();
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET next_poll_at = $next_poll_at, last_poll_error = $error, consecutive_poll_error_count += 1, lease_owner = NONE, lease_expires_at = NONE, updated_at = string::from(time::now()) WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("next_poll_at", value(next_poll_at.to_owned())),
                ("error", value(bounded)),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> Result<Vec<McpTaskRow>> {
        let owner_id = self.owner_id.clone();
        let now = now.to_owned();
        let lease_owner = lease_owner.to_owned();
        let lease_expires_at = lease_expires_at.to_owned();
        let limit = limit.clamp(1, 128) as i64;
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut selected = transaction
                        .query("SELECT * FROM mcp_task WHERE owner_id = $owner AND cancel_requested = true AND status NOT IN ['completed', 'failed', 'cancelled'] AND next_cancel_at <= $now AND (lease_expires_at = NONE OR lease_expires_at <= $now) ORDER BY next_cancel_at ASC, record_id ASC LIMIT $limit;")
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("now", value(now.clone())))
                        .bind(("limit", value(limit)))
                        .await.map_err(Self::storage_error)?
                        .check().map_err(Self::storage_error)?;
                    let records = selected.take::<Vec<McpTaskRecord>>(0).map_err(Self::storage_error)?;
                    let mut claimed = Vec::with_capacity(records.len());
                    for record in records {
                        let attempt = record.cancel_attempt_count.saturating_add(1);
                        let mut updated = transaction
                            .query("UPDATE mcp_task SET lease_owner = $lease_owner, lease_expires_at = $lease_expires_at, cancel_attempt_count = $attempt, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND cancel_requested = true AND status NOT IN ['completed', 'failed', 'cancelled'] RETURN AFTER;")
                            .bind(("lease_owner", value(lease_owner.clone())))
                            .bind(("lease_expires_at", value(lease_expires_at.clone())))
                            .bind(("attempt", value(attempt)))
                            .bind(("now", value(now.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .bind(("id", value(record.record_id)))
                            .await.map_err(Self::storage_error)?
                            .check().map_err(Self::storage_error)?;
                        if let Some(row) = updated.take::<Vec<McpTaskRecord>>(0).map_err(Self::storage_error)?.into_iter().next() {
                            claimed.push(Self::row(row));
                        }
                    }
                    Ok(claimed)
                })
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> Result<bool> {
        if !matches!(status, "completed" | "failed" | "cancelled") {
            return Err(PhoenixError::Invalid("MCP cancellation must return a terminal status".into()));
        }
        if result_json.is_some_and(|s| s.len() > 65_536) || error.is_some_and(|s| s.len() > 4_000) {
            return Err(PhoenixError::Invalid("MCP cancellation payload exceeds its allowed size".into()));
        }
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET status = $status, result_json = $result, error = $error, completed_at = $completed_at, next_poll_at = NONE, next_cancel_at = NONE, last_cancel_error = NONE, lease_owner = NONE, lease_expires_at = NONE, updated_at = $completed_at WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= $completed_at AND cancel_requested = true AND status NOT IN ['completed', 'failed', 'cancelled'] RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("status", value(status.to_owned())),
                ("result", value(result_json.map(str::to_owned))),
                ("error", value(error.map(str::to_owned))),
                ("completed_at", value(completed_at.to_owned())),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> Result<bool> {
        let bounded = error.chars().take(4_000).collect::<String>();
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET next_cancel_at = $next_cancel_at, last_cancel_error = $error, lease_owner = NONE, lease_expires_at = NONE, updated_at = string::from(time::now()) WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("next_cancel_at", value(next_cancel_at.to_owned())),
                ("error", value(bounded)),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }
}
