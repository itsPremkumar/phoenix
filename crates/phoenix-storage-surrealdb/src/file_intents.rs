//! Transactional SurrealDB reservations for concurrent agent file writes.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use phoenix_storage::{FileIntentRepository, FileWriteIntentRow};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{SurrealEngine, value};

#[derive(Debug, Clone, SurrealValue)]
struct FileIntentRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: Option<String>,
    run_id: Option<String>,
    path: String,
    scope_prefix: Option<String>,
    recursive: bool,
    operation: String,
    tool: String,
    state: String,
    created_at: Datetime,
    heartbeat_at: Option<Datetime>,
    finished_at: Option<Datetime>,
    reconciled_by: Option<String>,
    resolution_reason: Option<String>,
}

#[derive(Debug, Clone, SurrealValue)]
struct FileIntentResolutionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    intent_id: String,
    actor: String,
    outcome: String,
    reason: String,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealFileIntentRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealFileIntentRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        let message = error.to_string();
        if message.contains("FILE_WRITE_INTENT_CONFLICT") {
            PhoenixError::PermissionDenied(
                "another agent has an active write intent for this path".into(),
            )
        } else {
            PhoenixError::Storage(message)
        }
    }
}

#[async_trait]
impl FileIntentRepository for SurrealFileIntentRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn FileIntentRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn begin_file_write(
        &self,
        thread_id: Option<ThreadId>,
        run_id: Option<RunId>,
        path: &str,
        operation: &str,
        tool: &str,
    ) -> Result<String> {
        let path = path.trim();
        if path.is_empty() || path.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "file intent path must be 1-4096 bytes".into(),
            ));
        }
        if operation.is_empty() || operation.len() > 32 || tool.is_empty() || tool.len() > 64 {
            return Err(PhoenixError::Invalid(
                "file intent operation or tool name is invalid".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let thread = thread_id.map(|value| value.to_string());
        let run = run_id.map(|value| value.to_string());
        let (recursive, scope_prefix) = if path == "**" {
            (true, Some(String::new()))
        } else if let Some(prefix) = path.strip_suffix("/**") {
            (true, Some(format!("{prefix}/")))
        } else {
            (false, None)
        };
        // All path intents share one owner-scoped serialization row. This makes overlapping
        // file/directory scopes race-safe even when their path-specific lock keys differ.
        let guard_id = phoenix_storage::artifacts::content_digest(self.owner_id.as_bytes());
        let statement = "BEGIN TRANSACTION; LET $run_owner = SELECT VALUE owner_id FROM run WHERE record_id = $run_key LIMIT 1; LET $thread_owner = SELECT VALUE owner_id FROM thread WHERE record_id = $thread_key LIMIT 1; LET $effective_owner = IF array::len($run_owner) > 0 { $run_owner[0] } ELSE IF array::len($thread_owner) > 0 { $thread_owner[0] } ELSE { $owner }; LET $guard = UPSERT type::record('artifact_lineage_guard', $guard_id) SET record_id = $guard_id, owner_id = $guard_owner, path = $guard_path, sequence = (sequence ?? 0) + 1, updated_at = time::now() RETURN AFTER; UPDATE file_write_intent SET state = 'expired', finished_at = time::now() WHERE owner_id = $effective_owner AND state = 'active' AND (heartbeat_at ?? created_at) < time::now() - 10m AND (path = $path OR path = '**' OR $path = '**' OR (recursive = true AND string::starts_with($path, scope_prefix ?? '')) OR ($recursive = true AND string::starts_with(path, $scope_prefix ?? ''))); LET $active = SELECT record_id FROM file_write_intent WHERE owner_id = $effective_owner AND state = 'active' AND (path = $path OR path = '**' OR $path = '**' OR (recursive = true AND string::starts_with($path, scope_prefix ?? '')) OR ($recursive = true AND string::starts_with(path, $scope_prefix ?? '')) ) LIMIT 1; IF array::len($active) > 0 { THROW 'FILE_WRITE_INTENT_CONFLICT'; }; CREATE type::record('file_write_intent', $id) CONTENT { record_id: $id, owner_id: $effective_owner, thread_id: $thread, run_id: $run, path: $path, scope_prefix: $scope_prefix, recursive: $recursive, operation: $operation, tool: $tool, state: 'active', created_at: time::now(), heartbeat_at: time::now(), finished_at: NONE, reconciled_by: NONE, resolution_reason: NONE } RETURN AFTER; COMMIT TRANSACTION;";
        let _: Vec<FileIntentRecord> = self
            .engine
            .query_with_at(
                statement,
                vec![
                    ("id", value(id.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("guard_owner", value(self.owner_id.clone())),
                    ("guard_id", value(guard_id)),
                    ("guard_path", value("__write_intent_serialization__")),
                    ("run_key", value(run.clone().unwrap_or_default())),
                    ("thread_key", value(thread.clone().unwrap_or_default())),
                    ("thread", crate::engine::optional(thread)),
                    ("run", crate::engine::optional(run)),
                    ("path", value(path.to_owned())),
                    ("scope_prefix", crate::engine::optional(scope_prefix)),
                    ("recursive", value(recursive)),
                    ("operation", value(operation.to_owned())),
                    ("tool", value(tool.to_owned())),
                ],
                8,
            )
            .await
            .map_err(Self::storage)?;
        Ok(id)
    }

    async fn finish_file_write(&self, intent_id: &str, succeeded: bool) -> Result<bool> {
        let state = if succeeded { "succeeded" } else { "failed" };
        let rows: Vec<FileIntentRecord> = self
            .engine
            .query_with(
                "UPDATE file_write_intent SET state = $state, finished_at = time::now() WHERE record_id = $id AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![("state", value(state)), ("id", value(intent_id)), ("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }

    async fn renew_file_write(&self, intent_id: &str) -> Result<bool> {
        let rows: Vec<FileIntentRecord> = self
            .engine
            .query_with(
                "UPDATE file_write_intent SET heartbeat_at = time::now() WHERE record_id = $id AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![("id", value(intent_id)), ("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }

    async fn list_file_write_intents(
        &self,
        active_only: bool,
        limit: usize,
    ) -> Result<Vec<FileWriteIntentRow>> {
        let records: Vec<FileIntentRecord> = self
            .engine
            .query_with(
                "SELECT * FROM file_write_intent WHERE owner_id = $owner AND ($active = false OR state = 'active') ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("active", value(active_only)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(records
            .into_iter()
            .map(|record| FileWriteIntentRow {
                id: record.record_id,
                thread_id: record.thread_id,
                run_id: record.run_id,
                path: record.path,
                scope_prefix: record.scope_prefix,
                recursive: record.recursive,
                operation: record.operation,
                tool: record.tool,
                state: record.state,
                created_at: record.created_at.to_string(),
                heartbeat_at: record.heartbeat_at.map(|at| at.to_string()),
                finished_at: record.finished_at.map(|at| at.to_string()),
                reconciled_by: record.reconciled_by,
                resolution_reason: record.resolution_reason,
            })
            .collect())
    }

    async fn reconcile_file_write_intent(
        &self,
        intent_id: &str,
        succeeded: bool,
        actor: &str,
        reason: &str,
    ) -> Result<bool> {
        let actor = actor.trim();
        let reason = reason.trim();
        if actor.is_empty() || actor.len() > 256 || reason.is_empty() || reason.len() > 2048 {
            return Err(PhoenixError::Invalid(
                "intent reconciliation requires an actor and a 1-2048 byte reason".into(),
            ));
        }
        let resolution_id = phoenix_core::EventId::new().to_string();
        let outcome = if succeeded {
            "reconciled_succeeded"
        } else {
            "reconciled_failed"
        };
        let query = "BEGIN TRANSACTION; LET $updated = UPDATE file_write_intent SET state = $outcome, finished_at = time::now(), reconciled_by = $actor, resolution_reason = $reason WHERE record_id = $id AND owner_id = $owner AND state = 'active' AND (heartbeat_at ?? created_at) < time::now() - 10m RETURN AFTER; IF array::len($updated) > 0 { CREATE type::record('file_write_intent_resolution', $resolution_id) CONTENT { record_id: $resolution_id, owner_id: $owner, intent_id: $id, actor: $actor, outcome: $outcome, reason: $reason, created_at: time::now() }; }; COMMIT TRANSACTION; SELECT * FROM file_write_intent_resolution WHERE record_id = $resolution_id LIMIT 1;";
        let records: Vec<FileIntentResolutionRecord> = self
            .engine
            .query_with_at(
                query,
                vec![
                    ("id", value(intent_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("actor", value(actor)),
                    ("reason", value(reason)),
                    ("outcome", value(outcome)),
                    ("resolution_id", value(resolution_id)),
                ],
                4,
            )
            .await
            .map_err(Self::storage)?;
        Ok(!records.is_empty())
    }
}
