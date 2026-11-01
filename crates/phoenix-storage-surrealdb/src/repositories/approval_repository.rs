//! Phoenix approval repository backed by SurrealDB.

use crate::{ApprovalRepository, ApprovalRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::RecordIdKey;

use crate::{ApprovalRecord, SurrealCoreStore};

#[derive(Clone)]
pub struct SurrealApprovalRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealApprovalRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn key(key: &RecordIdKey) -> String {
        match key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            _ => serde_json::to_string(key).unwrap_or_default(),
        }
    }

    fn approval_row(approval: ApprovalRecord) -> ApprovalRow {
        ApprovalRow {
            id: approval.record_id,
            run_id: approval
                .run_id
                .map(|id| Self::key(&id.key))
                .unwrap_or_default(),
            thread_id: approval.thread_id.map(|id| Self::key(&id.key)),
            call_id: Some(approval.call_id),
            tool: approval.tool_name,
            args_json: approval.arguments,
            argument_digest: approval.argument_digest,
            risk: approval.risk.unwrap_or_default(),
            reason: approval.reason,
            state: approval.state,
            decision_scope: approval.decision_scope,
            created_at: Some(approval.created_at.to_string()),
            expires_at: approval.expires_at.map(|dt| dt.to_string()),
            decided_at: approval.decided_at.map(|dt| dt.to_string()),
            actor: approval.decided_by,
            consumed_at: approval.consumed_at.map(|dt| dt.to_string()),
            note: approval.note,
        }
    }
}

#[async_trait]
impl ApprovalRepository for SurrealApprovalRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()> {
        let record = approval_row_to_record(approval, &self.owner_id)?;
        self.core
            .create_approval_for_owner(&record)
            .await
            .map_err(Self::storage_error)
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>> {
        self.core
            .get_approval_for_owner(&self.owner_id, id)
            .await
            .map(|record| record.map(Self::approval_row))
            .map_err(Self::storage_error)
    }

    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>> {
        self.core
            .get_approval_for_call_for_owner(&self.owner_id, run_id, call_id)
            .await
            .map(|record| record.map(Self::approval_row))
            .map_err(Self::storage_error)
    }

    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        self.core
            .list_pending_approvals_for_owner(&self.owner_id, limit)
            .await
            .map(|records| records.into_iter().map(Self::approval_row).collect())
            .map_err(Self::storage_error)
    }

    async fn list_resumable_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        self.core
            .list_resumable_approvals_for_owner(&self.owner_id, limit)
            .await
            .map(|records| records.into_iter().map(Self::approval_row).collect())
            .map_err(Self::storage_error)
    }

    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow> {
        self.core
            .decide_tool_approval_for_owner(approval_id, &self.owner_id, allow, actor, note, scope)
            .await
            .map(Self::approval_row)
            .map_err(Self::storage_error)
    }

    async fn consume_tool_approval(&self, approval_id: &str) -> Result<ApprovalRow> {
        self.core
            .consume_tool_approval_for_owner_record(&self.owner_id, approval_id)
            .await
            .map(Self::approval_row)
            .map_err(Self::storage_error)
    }

    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool> {
        self.core
            .expire_tool_approval_for_owner(&self.owner_id, approval_id)
            .await
            .map_err(Self::storage_error)
    }

    async fn revoke_tool_approval(&self, approval_id: &str, reason: &str) -> Result<()> {
        self.core
            .revoke_tool_approval_for_owner(&self.owner_id, approval_id, reason)
            .await
            .map_err(Self::storage_error)
    }

    async fn create_tool_approval(
        &self,
        approval: &ApprovalRow,
        checkpoint_json: &str,
    ) -> Result<()> {
        let record = approval_row_to_record(approval, &self.owner_id)?;
        self.core
            .create_tool_approval_for_owner_with_checkpoint(&record, checkpoint_json)
            .await
            .map(|_| ())
            .map_err(Self::storage_error)
    }
}

/// Convert an ApprovalRow (domain type) to ApprovalRecord (storage type).
fn approval_row_to_record(approval: &ApprovalRow, owner_id: &str) -> Result<ApprovalRecord> {
    let run_id = if approval.run_id.is_empty() {
        None
    } else {
        Some(surrealdb::types::RecordId::new(
            "run",
            approval.run_id.as_str(),
        ))
    };

    let thread_id = approval
        .thread_id
        .as_deref()
        .map(|id| surrealdb::types::RecordId::new("thread", id));

    let parse_time =
        |raw: Option<&str>, field: &str| -> Result<Option<surrealdb::types::Datetime>> {
            raw.map(|value| {
                value.parse().map_err(|error| {
                    PhoenixError::Invalid(format!("invalid approval {field}: {error}"))
                })
            })
            .transpose()
        };
    let created_at = parse_time(approval.created_at.as_deref(), "created_at")?
        .unwrap_or_else(surrealdb::types::Datetime::now);
    let expires_at = parse_time(approval.expires_at.as_deref(), "expires_at")?;
    let decided_at = parse_time(approval.decided_at.as_deref(), "decided_at")?;
    let consumed_at = parse_time(approval.consumed_at.as_deref(), "consumed_at")?;

    Ok(ApprovalRecord {
        id: surrealdb::types::RecordId::new("approval", approval.id.as_str()),
        record_id: approval.id.clone(),
        owner_id: owner_id.to_string(),
        run_id,
        thread_id,
        call_id: approval.call_id.clone().unwrap_or_default(),
        tool_name: approval.tool.clone(),
        arguments: approval.args_json.clone(),
        args_redacted: None,
        argument_digest: approval.argument_digest.clone(),
        risk: Some(approval.risk.clone()),
        state: approval.state.clone(),
        decided_by: approval.actor.clone(),
        decided_at,
        expires_at,
        consumed_at,
        decision_scope: approval.decision_scope.clone(),
        note: approval.note.clone(),
        reason: approval.reason.clone(),
        created_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::value;
    use crate::runtime::SurrealRepositories;

    #[tokio::test]
    async fn in_memory_approval_repository_works() {
        let repositories = SurrealRepositories::open_in_memory("test-owner")
            .await
            .expect("repositories open");

        let approval_repo = repositories.core.clone();

        // The decide path validates that the referenced run exists for the
        // owner, so the referenced rows are created first — with the exact
        // record ids the approval links to.
        repositories
            .engine
            .execute(
                "CREATE type::record('thread', 'test-thread-1') SET record_id = 'test-thread-1', owner_id = 'test-owner', created_at = time::now(), updated_at = time::now();",
            )
            .await
            .expect("thread row");
        repositories
            .engine
            .execute(
                "CREATE type::record('run', 'test-run-1') SET record_id = 'test-run-1', owner_id = 'test-owner', state = 'awaiting_approval', started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("run row");

        // Test create and get approval
        let approval = ApprovalRecord {
            id: SurrealCoreStore::id("approval", "test-approval-1"),
            record_id: "test-approval-1".to_string(),
            owner_id: "test-owner".to_string(),
            run_id: Some(SurrealCoreStore::id("run", "test-run-1")),
            thread_id: Some(SurrealCoreStore::id("thread", "test-thread-1")),
            call_id: "test-call-1".to_string(),
            tool_name: "test_tool".to_string(),
            arguments: Some(r#"{"arg": "value"}"#.to_string()),
            args_redacted: Some(r#"{"arg": "***"}"#.to_string()),
            argument_digest: Some("abc123".to_string()),
            risk: Some("low".to_string()),
            state: "pending".to_string(),
            decided_by: None,
            decided_at: None,
            expires_at: Some(surrealdb::types::Datetime::from(
                chrono::Utc::now() + chrono::Duration::hours(1),
            )),
            consumed_at: None,
            decision_scope: None,
            note: None,
            reason: Some("Test approval".to_string()),
            created_at: surrealdb::types::Datetime::now(),
        };

        approval_repo
            .create_approval_for_owner(&approval)
            .await
            .expect("create approval");

        let fetched = approval_repo
            .get_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("get approval");
        assert!(fetched.is_some());
        assert_eq!(fetched.unwrap().record_id, "test-approval-1");

        // Test get approval for call
        let by_call = approval_repo
            .get_approval_for_call_for_owner("test-owner", "test-run-1", "test-call-1")
            .await
            .expect("get approval for call");
        assert!(by_call.is_some());
        assert_eq!(by_call.unwrap().call_id, "test-call-1");

        // Test list pending
        let pending = approval_repo
            .list_pending_approvals_for_owner("test-owner", 10)
            .await
            .expect("list pending");
        assert!(!pending.is_empty());

        // Consumption is only valid after an operator has decided the approval.
        approval_repo
            .engine()
            .execute_with(
                "UPDATE $id SET state = 'approved' WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(SurrealCoreStore::id("approval", "test-approval-1")),
                    ),
                    ("owner", value("test-owner")),
                ],
            )
            .await
            .expect("decide approval for consume fixture");

        // Test consume
        let consumed = approval_repo
            .consume_tool_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("consume approval");
        assert!(consumed);

        // A second consume is refused: the approval is one-time.
        let again = approval_repo
            .consume_tool_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("second consume");
        assert!(!again);

        // Test expire on non-existent
        let expired = approval_repo
            .expire_tool_approval_for_owner("test-owner", "non-existent")
            .await
            .expect("expire approval");
        assert!(!expired);
    }
}
