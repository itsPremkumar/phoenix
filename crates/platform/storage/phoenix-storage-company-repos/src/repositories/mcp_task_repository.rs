use crate::{McpTaskRepository, McpTaskRow, SnapshotApplyRequest};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::SurrealValue;

use super::common::storage_error;
use crate::{engine::value, SurrealEngine};

/// Owners per keyset page when `list_worker_owners` drains the whole set.
const MCP_TASK_OWNER_PAGE_SIZE: usize = 500;

#[derive(Debug, Clone, SurrealValue)]
struct McpTaskRecord {
    record_id: String,
    owner_id: String,
    thread_id: String,
    run_id: Option<String>,
    tool_call_id: Option<String>,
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
    notification_run_id: Option<String>,
    notification_next_at: Option<String>,
    notification_lease_owner: Option<String>,
    notification_lease_expires_at: Option<String>,
    notification_dispatch_attempt: i64,
    notification_capacity_wait_count: i64,
    lease_owner: Option<String>,
    lease_expires_at: Option<String>,
    completed_at: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct McpTaskOwnerRecord {
    owner_id: String,
}

#[derive(Clone)]
pub struct SurrealMcpTaskRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealMcpTaskRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    fn row(record: McpTaskRecord) -> McpTaskRow {
        McpTaskRow {
            id: record.record_id,
            owner_id: record.owner_id,
            thread_id: record.thread_id,
            run_id: record.run_id,
            tool_call_id: record.tool_call_id,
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
            notification_run_id: record.notification_run_id,
            notification_next_at: record.notification_next_at,
            notification_lease_owner: record.notification_lease_owner,
            notification_lease_expires_at: record.notification_lease_expires_at,
            notification_dispatch_attempt: record.notification_dispatch_attempt.max(0) as u32,
            notification_capacity_wait_count: record.notification_capacity_wait_count.max(0) as u32,
            lease_owner: record.lease_owner,
            lease_expires_at: record.lease_expires_at,
            completed_at: record.completed_at,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }

    async fn create_terminal_notification(
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        owner_id: &str,
        task: &McpTaskRecord,
        error: Option<&str>,
        created_at: &str,
    ) -> crate::SurrealResult<()> {
        let id = format!("mcp-task:{}", task.record_id);
        let record_key = format!("{owner_id}|{id}");
        let subject = serde_json::json!({
            "task_id": task.record_id,
            "thread_id": task.thread_id,
            "server_id": task.server_id,
            "task_name": task.task_name,
            "status": task.status,
        })
        .to_string();
        let body = match error {
            Some(error) if !error.trim().is_empty() => format!(
                "Task `{}` on MCP server `{}` ended as {}: {}",
                task.task_name, task.server_id, task.status, error
            ),
            _ => format!(
                "Task `{}` on MCP server `{}` ended as {}.",
                task.task_name, task.server_id, task.status
            ),
        };
        let mut existing = transaction
            .query("SELECT record_id FROM ops_notification WHERE owner_id = $owner AND record_id = $id LIMIT 1;")
            .bind(("owner", value(owner_id.to_owned())))
            .bind(("id", value(id.clone())))
            .await
            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
        let existing: Vec<serde_json::Value> = existing
            .take(0)
            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
        if existing.is_empty() {
            transaction
                .query("CREATE type::record('ops_notification', $record_key) CONTENT { record_id: $id, owner_id: $owner, kind: 'mcp_task', title: $title, body: $body, subject: $subject, state: 'unread', read_at: NONE, created_at: $created_at } RETURN AFTER;")
                .bind(("record_key", value(record_key)))
                .bind(("id", value(id)))
                .bind(("owner", value(owner_id.to_owned())))
                .bind(("title", value(format!("MCP task {}", task.status))))
                .bind(("body", value(body)))
                .bind(("subject", value(subject)))
                .bind(("created_at", value(created_at.to_owned())))
                .await
                .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                .check()
                .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
        }
        Ok(())
    }

    /// One bounded keyset page of distinct worker owners ordered by owner id.
    ///
    /// `owner_id > $cursor` filters rows before the grouping, and every row of
    /// a group shares the same owner id, so the group keys themselves advance.
    /// `list_worker_owners` drains it and keeps its `Vec<String>` shape.
    async fn worker_owners_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<String>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement = String::from("SELECT owner_id FROM mcp_task");
        let mut bindings = vec![("limit", value(fetch as i64))];
        if let Some(cursor) = cursor {
            statement.push_str(" WHERE owner_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" GROUP BY owner_id ORDER BY owner_id ASC LIMIT $limit;");
        let mut rows: Vec<McpTaskOwnerRecord> = self
            .engine
            .query_with(&statement, bindings)
            .await
            .map_err(Self::storage_error)?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.owner_id.clone())
        } else {
            None
        };
        Ok((rows.into_iter().map(|row| row.owner_id).collect(), next))
    }
}

#[async_trait]
impl McpTaskRepository for SurrealMcpTaskRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn McpTaskRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn list_worker_owners(&self) -> Result<Vec<String>> {
        let mut owners = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .worker_owners_page(cursor.as_deref(), MCP_TASK_OWNER_PAGE_SIZE)
                .await?;
            owners.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(owners)
    }

    async fn insert(&self, task: &McpTaskRow) -> Result<()> {
        task.validate()?;
        if task.owner_id != self.owner_id {
            return Err(PhoenixError::Invalid(
                "MCP task owner does not match its repository scope".into(),
            ));
        }
        let record = McpTaskRecord {
            record_id: task.id.clone(),
            owner_id: task.owner_id.clone(),
            thread_id: task.thread_id.clone(),
            run_id: task.run_id.clone(),
            tool_call_id: task.tool_call_id.clone(),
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
            notification_run_id: task.notification_run_id.clone(),
            notification_next_at: task.notification_next_at.clone(),
            notification_lease_owner: task.notification_lease_owner.clone(),
            notification_lease_expires_at: task.notification_lease_expires_at.clone(),
            notification_dispatch_attempt: task.notification_dispatch_attempt as i64,
            notification_capacity_wait_count: task.notification_capacity_wait_count as i64,
            lease_owner: task.lease_owner.clone(),
            lease_expires_at: task.lease_expires_at.clone(),
            completed_at: task.completed_at.clone(),
            created_at: task.created_at.clone(),
            updated_at: task.updated_at.clone(),
        };
        let owner_id = task.owner_id.clone();
        let record_id = task.id.clone();
        let is_terminal = matches!(task.status.as_str(), "completed" | "failed" | "cancelled");
        let notification_error = task.error.clone();
        let created_at = task
            .completed_at
            .clone()
            .unwrap_or_else(|| task.created_at.clone());
        self.engine
            .transaction(move |transaction| Box::pin(async move {
                transaction
                    .query("CREATE type::record('mcp_task', $record_id) CONTENT $record RETURN AFTER;")
                    .bind(("record_id", value(record_id)))
                    .bind(("record", value(record.clone())))
                    .await
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .check()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if is_terminal {
                    Self::create_terminal_notification(
                        transaction,
                        &owner_id,
                        &record,
                        notification_error.as_deref(),
                        &created_at,
                    )
                    .await
                    .map_err(storage_error)?;
                }
                Ok(())
            }))
            .await
            .map_err(storage_error)?;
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
        ).await.map_err(storage_error)?;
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
        ).await.map_err(storage_error)?;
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
            "UPDATE mcp_task SET status = $status, result_json = $result, error = $error, updated_at = type::string(time::now()) WHERE owner_id = $owner AND thread_id = $thread AND record_id = $id RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("id", value(task_id.to_owned())),
                ("status", value(status.to_owned())),
                ("result", value(result_json.map(str::to_owned))),
                ("error", value(error.map(str::to_owned))),
            ],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> Result<bool> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET cancel_requested = true, next_cancel_at = type::string(time::now()), lease_owner = NONE, lease_expires_at = NONE, updated_at = type::string(time::now()) WHERE owner_id = $owner AND thread_id = $thread AND record_id = $id AND cancel_requested = false AND status NOT IN ['completed', 'failed', 'cancelled'] RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("thread", value(thread_id.to_owned())),
                ("id", value(task_id.to_owned())),
            ],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_pollable(&self, limit: usize) -> Result<Vec<McpTaskRow>> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "SELECT * FROM mcp_task WHERE owner_id = $owner AND status IN ['submitted', 'working', 'input_required'] ORDER BY updated_at ASC, record_id ASC LIMIT $limit;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn claim_notification_work(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> Result<Vec<McpTaskRow>> {
        let owner = self.owner_id.clone();
        let now = now.to_owned();
        let lease_owner = lease_owner.to_owned();
        let lease_expires_at = lease_expires_at.to_owned();
        let limit = limit.clamp(1, 128) as i64;
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut selected = transaction.query("SELECT * FROM mcp_task WHERE owner_id = $owner AND status IN ['completed', 'failed', 'cancelled'] AND notification_status IN ['pending', 'dispatched'] AND notification_next_at <= $now AND (notification_lease_expires_at = NONE OR notification_lease_expires_at <= $now) ORDER BY notification_next_at ASC, record_id ASC LIMIT $limit;")
                .bind(("owner", value(owner.clone())))
                .bind(("now", value(now.clone())))
                .bind(("limit", value(limit)))
                .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let records = selected.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let mut claimed = Vec::with_capacity(records.len());
            for record in records {
                let mut update = transaction.query("UPDATE mcp_task SET notification_lease_owner = $lease_owner, notification_lease_expires_at = $expires, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND status IN ['completed', 'failed', 'cancelled'] AND notification_status IN ['pending', 'dispatched'] AND notification_next_at <= $now AND (notification_lease_expires_at = NONE OR notification_lease_expires_at <= $now) RETURN AFTER;")
                    .bind(("lease_owner", value(lease_owner.clone())))
                    .bind(("expires", value(lease_expires_at.clone())))
                    .bind(("now", value(now.clone())))
                    .bind(("owner", value(owner.clone())))
                    .bind(("id", value(record.record_id)))
                    .await.map_err(|error| PhoenixError::Storage(error.to_string()))?.check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if let Some(row) = update.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?.into_iter().next() {
                    claimed.push(Self::row(row));
                }
            }
            Ok(claimed)
        })).await.map_err(storage_error)
    }

    async fn mark_notification_dispatched(
        &self,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        next_notification_at: &str,
        dispatched_at: &str,
    ) -> Result<bool> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET notification_status = 'dispatched', notification_run_id = $run_id, notification_next_at = $next_at, notification_dispatch_attempt += 1, notification_attempt_count += 1, notification_capacity_wait_count = 0, notification_error = NONE, notification_lease_owner = NONE, notification_lease_expires_at = NONE, updated_at = $at WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= $at AND notification_status = 'pending' RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(task_id.to_owned())), ("lease_owner", value(lease_owner.to_owned())), ("run_id", value(run_id.to_owned())), ("next_at", value(next_notification_at.to_owned())), ("at", value(dispatched_at.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn finish_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        delivered: bool,
        next_notification_at: Option<&str>,
        error: Option<&str>,
        observed_at: &str,
    ) -> Result<bool> {
        let next_status = if delivered { "delivered" } else { "pending" };
        let bounded = error.map(|value| value.chars().take(4_000).collect::<String>());
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET notification_status = $status, notification_error = $error, notification_run_id = IF $status = 'delivered' THEN notification_run_id ELSE NONE END, notification_next_at = $next_at, notification_lease_owner = NONE, notification_lease_expires_at = NONE, updated_at = $at WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= $at AND notification_status = 'dispatched' RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(task_id.to_owned())), ("lease_owner", value(lease_owner.to_owned())), ("status", value(next_status)), ("error", value(bounded)), ("next_at", value(next_notification_at.map(str::to_owned))), ("at", value(observed_at.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn defer_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        observed_at: &str,
    ) -> Result<bool> {
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET notification_next_at = $next_at, notification_lease_owner = NONE, notification_lease_expires_at = NONE, updated_at = $at WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= $at AND notification_status = 'dispatched' AND notification_run_id != NONE RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(task_id.to_owned())), ("lease_owner", value(lease_owner.to_owned())), ("next_at", value(next_notification_at.to_owned())), ("at", value(observed_at.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn release_notification_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: Option<&str>,
        count_failure: bool,
    ) -> Result<bool> {
        let bounded = error.map(|value| value.chars().take(4_000).collect::<String>());
        let query = if count_failure {
            "UPDATE mcp_task SET notification_status = 'pending', notification_error = $error, notification_attempt_count += 1, notification_capacity_wait_count = 0, notification_next_at = $next_at, notification_lease_owner = NONE, notification_lease_expires_at = NONE, notification_run_id = NONE, updated_at = type::string(time::now()) WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= type::string(time::now()) RETURN AFTER;"
        } else {
            "UPDATE mcp_task SET notification_status = 'pending', notification_error = $error, notification_next_at = $next_at, notification_lease_owner = NONE, notification_lease_expires_at = NONE, notification_run_id = NONE, updated_at = type::string(time::now()) WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= type::string(time::now()) RETURN AFTER;"
        };
        let rows: Vec<McpTaskRecord> = self
            .engine
            .query_with(
                query,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(task_id.to_owned())),
                    ("lease_owner", value(lease_owner.to_owned())),
                    ("next_at", value(next_notification_at.to_owned())),
                    ("error", value(bounded)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn defer_notification_capacity(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: &str,
        deferred_at: &str,
    ) -> Result<bool> {
        let bounded = error.chars().take(4_000).collect::<String>();
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET notification_status = 'pending', notification_error = $error, notification_capacity_wait_count += 1, notification_next_at = $next_at, notification_lease_owner = NONE, notification_lease_expires_at = NONE, notification_run_id = NONE, updated_at = $at WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= $at AND notification_status = 'pending' RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(task_id.to_owned())), ("lease_owner", value(lease_owner.to_owned())), ("next_at", value(next_notification_at.to_owned())), ("error", value(bounded)), ("at", value(deferred_at.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn dead_letter_notification(
        &self,
        task_id: &str,
        lease_owner: &str,
        error: &str,
        count_failure: bool,
        dead_lettered_at: &str,
    ) -> Result<bool> {
        let bounded = error.chars().take(4_000).collect::<String>();
        let rows: Vec<McpTaskRecord> = self.engine.query_with(
            "UPDATE mcp_task SET notification_status = 'failed', notification_error = $error, notification_attempt_count += $failure, notification_next_at = NONE, notification_lease_owner = NONE, notification_lease_expires_at = NONE, updated_at = $at WHERE owner_id = $owner AND record_id = $id AND notification_lease_owner = $lease_owner AND notification_lease_expires_at >= $at RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(task_id.to_owned())), ("lease_owner", value(lease_owner.to_owned())), ("error", value(bounded)), ("failure", value(if count_failure { 1_i64 } else { 0_i64 })), ("at", value(dead_lettered_at.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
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
                        .await.map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let records = selected.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let mut claimed = Vec::with_capacity(records.len());
                    for mut record in records {
                        record.lease_owner = Some(lease_owner.clone());
                        record.lease_expires_at = Some(lease_expires_at.clone());
                        record.poll_attempt_count = record.poll_attempt_count.saturating_add(1);
                        record.updated_at = now.clone();
                        let mut updated = transaction
                            .query("UPDATE mcp_task SET lease_owner = $lease_owner, lease_expires_at = $lease_expires_at, poll_attempt_count = $attempt, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND cancel_requested = false AND status IN ['submitted', 'working', 'input_required'] AND next_poll_at <= $now AND (lease_expires_at = NONE OR lease_expires_at <= $now) RETURN AFTER;")
                            .bind(("lease_owner", value(lease_owner.clone())))
                            .bind(("lease_expires_at", value(lease_expires_at.clone())))
                            .bind(("attempt", value(record.poll_attempt_count)))
                            .bind(("now", value(now.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .bind(("id", value(record.record_id.clone())))
                            .await.map_err(|error| PhoenixError::Storage(error.to_string()))?
                            .check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        if let Some(row) = updated.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?.into_iter().next() {
                            claimed.push(Self::row(row));
                        }
                    }
                    Ok(claimed)
                })
            })
            .await
            .map_err(storage_error)
    }

    async fn apply_snapshot(&self, request: SnapshotApplyRequest<'_>) -> Result<bool> {
        let SnapshotApplyRequest {
            task_id,
            lease_owner,
            status,
            result_json,
            result_preview,
            result_truncated,
            result_artifact_json,
            input_required_json,
            error,
            next_poll_at,
            polled_at,
        } = request;
        if !matches!(
            status,
            "submitted" | "working" | "input_required" | "completed" | "failed" | "cancelled"
        ) {
            return Err(PhoenixError::Invalid("unsupported MCP task status".into()));
        }
        if result_json.is_some_and(|s| s.len() > 65_536)
            || result_preview.is_some_and(|s| s.len() > 8_000)
            || result_artifact_json.is_some_and(|s| s.len() > 65_536)
            || input_required_json.is_some_and(|s| s.len() > 65_536)
            || error.is_some_and(|s| s.len() > 4_000)
        {
            return Err(PhoenixError::Invalid(
                "MCP task status payload exceeds its allowed size".into(),
            ));
        }
        let terminal = matches!(status, "completed" | "failed" | "cancelled");
        let owner_id = self.owner_id.clone();
        let task_id = task_id.to_owned();
        let lease_owner = lease_owner.to_owned();
        let status = status.to_owned();
        let result_json = result_json.map(str::to_owned);
        let result_preview = result_preview.map(str::to_owned);
        let result_artifact_json = result_artifact_json.map(str::to_owned);
        let input_required_json = input_required_json.map(str::to_owned);
        let error = error.map(str::to_owned);
        let next_poll_at = next_poll_at.map(str::to_owned);
        let polled_at = polled_at.to_owned();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut updated = transaction
                        .query("UPDATE mcp_task SET status = $status, result_json = $result, result_preview = $preview, result_truncated = $truncated, result_artifact_json = $artifact, input_required_json = $input_required, error = $error, next_poll_at = $next_poll_at, last_polled_at = $polled_at, last_poll_error = NONE, consecutive_poll_error_count = 0, lease_owner = NONE, lease_expires_at = NONE, completed_at = $completed_at, notification_status = $notification_status, notification_error = NONE, notification_next_at = $notification_next_at, notification_run_id = NONE, notification_attempt_count = 0, notification_lease_owner = NONE, notification_lease_expires_at = NONE, updated_at = $polled_at WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= $polled_at AND cancel_requested = false RETURN AFTER;")
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("id", value(task_id)))
                        .bind(("lease_owner", value(lease_owner)))
                        .bind(("status", value(status.clone())))
                        .bind(("result", value(result_json)))
                        .bind(("preview", value(result_preview)))
                        .bind(("truncated", value(result_truncated)))
                        .bind(("artifact", value(result_artifact_json)))
                        .bind(("input_required", value(input_required_json)))
                        .bind(("error", value(error.clone())))
                        .bind(("next_poll_at", value(next_poll_at)))
                        .bind(("polled_at", value(polled_at.clone())))
                        .bind(("completed_at", value(if terminal { Some(polled_at.clone()) } else { None })))
                        .bind(("notification_status", value(if terminal { "pending" } else { "none" })))
                        .bind(("notification_next_at", value(if terminal { Some(polled_at.clone()) } else { None })))
                        .await
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .check()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows: Vec<McpTaskRecord> = updated.take(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if terminal && !rows.is_empty() {
                        Self::create_terminal_notification(
                            transaction,
                            &owner_id,
                            &rows[0],
                            error.as_deref(),
                            &polled_at,
                        )
                        .await?;
                    }
                    Ok(!rows.is_empty())
                })
            })
            .await
            .map_err(storage_error)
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
            "UPDATE mcp_task SET next_poll_at = $next_poll_at, last_poll_error = $error, consecutive_poll_error_count += 1, lease_owner = NONE, lease_expires_at = NONE, updated_at = type::string(time::now()) WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= type::string(time::now()) RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("next_poll_at", value(next_poll_at.to_owned())),
                ("error", value(bounded)),
            ],
        ).await.map_err(storage_error)?;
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
                        .await.map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let records = selected.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let mut claimed = Vec::with_capacity(records.len());
                    for record in records {
                        let attempt = record.cancel_attempt_count.saturating_add(1);
                        let mut updated = transaction
                            .query("UPDATE mcp_task SET lease_owner = $lease_owner, lease_expires_at = $lease_expires_at, cancel_attempt_count = $attempt, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND cancel_requested = true AND status NOT IN ['completed', 'failed', 'cancelled'] AND next_cancel_at <= $now AND (lease_expires_at = NONE OR lease_expires_at <= $now) RETURN AFTER;")
                            .bind(("lease_owner", value(lease_owner.clone())))
                            .bind(("lease_expires_at", value(lease_expires_at.clone())))
                            .bind(("attempt", value(attempt)))
                            .bind(("now", value(now.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .bind(("id", value(record.record_id)))
                            .await.map_err(|error| PhoenixError::Storage(error.to_string()))?
                            .check().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        if let Some(row) = updated.take::<Vec<McpTaskRecord>>(0).map_err(|error| PhoenixError::Storage(error.to_string()))?.into_iter().next() {
                            claimed.push(Self::row(row));
                        }
                    }
                    Ok(claimed)
                })
            })
            .await
            .map_err(storage_error)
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
            return Err(PhoenixError::Invalid(
                "MCP cancellation must return a terminal status".into(),
            ));
        }
        if result_json.is_some_and(|s| s.len() > 65_536) || error.is_some_and(|s| s.len() > 4_000) {
            return Err(PhoenixError::Invalid(
                "MCP cancellation payload exceeds its allowed size".into(),
            ));
        }
        let owner_id = self.owner_id.clone();
        let task_id = task_id.to_owned();
        let lease_owner = lease_owner.to_owned();
        let status = status.to_owned();
        let result_json = result_json.map(str::to_owned);
        let error = error.map(str::to_owned);
        let completed_at = completed_at.to_owned();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut updated = transaction
                        .query("UPDATE mcp_task SET status = $status, result_json = $result, error = $error, completed_at = $completed_at, next_poll_at = NONE, next_cancel_at = NONE, last_cancel_error = NONE, notification_status = 'pending', notification_error = NONE, notification_next_at = $completed_at, notification_run_id = NONE, notification_attempt_count = 0, notification_lease_owner = NONE, notification_lease_expires_at = NONE, lease_owner = NONE, lease_expires_at = NONE, updated_at = $completed_at WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= $completed_at AND cancel_requested = true AND status NOT IN ['completed', 'failed', 'cancelled'] RETURN AFTER;")
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("id", value(task_id)))
                        .bind(("lease_owner", value(lease_owner)))
                        .bind(("status", value(status)))
                        .bind(("result", value(result_json)))
                        .bind(("error", value(error.clone())))
                        .bind(("completed_at", value(completed_at.clone())))
                        .await
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .check()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows: Vec<McpTaskRecord> = updated.take(0).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if let Some(task) = rows.first() {
                        Self::create_terminal_notification(
                            transaction,
                            &owner_id,
                            task,
                            error.as_deref(),
                            &completed_at,
                        )
                        .await?;
                    }
                    Ok(!rows.is_empty())
                })
            })
            .await
            .map_err(storage_error)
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
            "UPDATE mcp_task SET next_cancel_at = $next_cancel_at, last_cancel_error = $error, lease_owner = NONE, lease_expires_at = NONE, updated_at = type::string(time::now()) WHERE owner_id = $owner AND record_id = $id AND lease_owner = $lease_owner AND lease_expires_at >= type::string(time::now()) RETURN AFTER;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(task_id.to_owned())),
                ("lease_owner", value(lease_owner.to_owned())),
                ("next_cancel_at", value(next_cancel_at.to_owned())),
                ("error", value(bounded)),
            ],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(owner: &str, n: usize) -> McpTaskRow {
        McpTaskRow {
            id: format!("task-{n:03}"),
            owner_id: owner.to_owned(),
            thread_id: "thread-1".into(),
            run_id: None,
            tool_call_id: None,
            server_id: "server-1".into(),
            driver_name: "driver".into(),
            remote_task_id: format!("remote-{n}"),
            task_name: "long operation".into(),
            status: "working".into(),
            poll_tool: "poll".into(),
            cancel_tool: None,
            result_json: None,
            result_preview: None,
            result_truncated: false,
            result_artifact_json: None,
            input_required_json: None,
            driver_data_json: "{}".into(),
            error: None,
            cancel_requested: false,
            last_polled_at: None,
            last_poll_error: None,
            poll_attempt_count: 0,
            consecutive_poll_error_count: 0,
            next_poll_at: None,
            cancel_attempt_count: 0,
            last_cancel_error: None,
            next_cancel_at: None,
            notification_status: "pending".into(),
            notification_error: None,
            notification_attempt_count: 0,
            notification_run_id: None,
            notification_next_at: None,
            notification_lease_owner: None,
            notification_lease_expires_at: None,
            notification_dispatch_attempt: 0,
            notification_capacity_wait_count: 0,
            lease_owner: None,
            lease_expires_at: None,
            completed_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    /// Task 10: `list_worker_owners` used to group the whole table in one
    /// statement. 120 owners at page size 50 must take exactly three bounded
    /// pages, every owner once, and the public list must still return all.
    #[tokio::test]
    async fn worker_owners_are_paged_and_walk_every_owner_once() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let repository = SurrealMcpTaskRepository::new(engine, "owner-000");
        for n in 0..120 {
            let owner = format!("owner-{n:03}");
            repository
                .scoped_to(&owner)
                .insert(&task(&owner, n))
                .await
                .expect("task persists");
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = repository
                .worker_owners_page(cursor.as_deref(), 50)
                .await
                .expect("page loads");
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            pages += 1;
            seen.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 owners at 50 per page is exactly three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no owner is returned by two pages");

        let all = repository
            .list_worker_owners()
            .await
            .expect("list drains every page");
        assert_eq!(
            all.len(),
            120,
            "the draining list still returns every owner"
        );
    }
}
