//! Backend-neutral persistence contract for approvals.

use async_trait::async_trait;
use phoenix_core::{ApprovalId, PhoenixError, Result, RunId, ThreadId};
use std::sync::Arc;

use crate::{ApprovalRow, Store};

#[async_trait]
pub trait ApprovalRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository>;

    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()>;
    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>>;
    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>>;
    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>>;
    /// Decide a pending approval and persist the run transition and audit event.
    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow>;
    /// Atomically consume a resolved approval once and return its exact approved payload.
    async fn consume_tool_approval(&self, approval_id: &str) -> Result<ApprovalRow>;
    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool>;
    async fn revoke_tool_approval(&self, approval_id: &str, reason: &str) -> Result<()>;
    async fn create_tool_approval(
        &self,
        approval: &ApprovalRow,
        checkpoint_json: &str,
    ) -> Result<()>;
}

#[async_trait]
impl ApprovalRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository> {
        Arc::new(ScopedSqliteApprovalRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()> {
        Store::create_approval(self, approval).await
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>> {
        Store::get_approval(
            self,
            id.parse()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?,
        )
        .await
    }

    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>> {
        Store::get_approval_for_call(
            self,
            &run_id
                .parse()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?,
            call_id,
        )
        .await
    }

    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        Store::list_pending_approvals(self, limit).await
    }

    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow> {
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        Store::decide_tool_approval(self, id, allow, actor, note, scope).await
    }

    async fn consume_tool_approval(&self, approval_id: &str) -> Result<ApprovalRow> {
        Store::consume_tool_approval(
            self,
            approval_id
                .parse()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?,
        )
        .await
    }

    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool> {
        Store::expire_tool_approval(
            self,
            approval_id
                .parse()
                .map_err(|error: phoenix_core::ids::IdParseError| {
                    PhoenixError::Invalid(error.to_string())
                })?,
        )
        .await
    }

    async fn revoke_tool_approval(&self, approval_id: &str, reason: &str) -> Result<()> {
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        Store::revoke_tool_approval(self, id, reason).await
    }

    async fn create_tool_approval(
        &self,
        approval: &ApprovalRow,
        checkpoint_json: &str,
    ) -> Result<()> {
        create_tool_approval(self, approval, checkpoint_json).await
    }
}

struct ScopedSqliteApprovalRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteApprovalRepository {
    async fn ensure_owned(&self, run_id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Runs, run_id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl ApprovalRepository for ScopedSqliteApprovalRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()> {
        self.ensure_owned(&approval.run_id).await?;
        self.store.create_approval(approval).await
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>> {
        let id = id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        let Some(approval) = self.store.get_approval(id).await? else {
            return Ok(None);
        };
        match self
            .store
            .resource_owner(crate::OwnedResource::Runs, &approval.run_id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                Ok(Some(approval))
            }
            _ => Ok(None),
        }
    }

    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>> {
        self.ensure_owned(run_id).await?;
        let run_id = run_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        self.store.get_approval_for_call(&run_id, call_id).await
    }

    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        let all = self.store.list_pending_approvals(limit * 2).await?;
        let mut result = Vec::new();
        for a in all {
            if matches!(
                self.store.resource_owner(crate::OwnedResource::Runs, &a.run_id).await?,
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id
            ) {
                result.push(a);
                if result.len() >= limit {
                    break;
                }
            }
        }
        Ok(result)
    }

    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow> {
        let approval =
            self.get_approval(approval_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "approval",
                    id: approval_id.to_string(),
                })?;
        self.ensure_owned(&approval.run_id).await?;
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        self.store
            .decide_tool_approval(id, allow, actor, note, scope)
            .await
    }

    async fn consume_tool_approval(&self, approval_id: &str) -> Result<ApprovalRow> {
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        let approval =
            self.store
                .get_approval(id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "approval",
                    id: approval_id.to_string(),
                })?;
        self.ensure_owned(&approval.run_id).await?;
        self.store.consume_tool_approval(id).await
    }

    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool> {
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        let approval =
            self.store
                .get_approval(id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "approval",
                    id: approval_id.to_string(),
                })?;
        self.ensure_owned(&approval.run_id).await?;
        self.store.expire_tool_approval(id).await
    }

    async fn revoke_tool_approval(&self, approval_id: &str, reason: &str) -> Result<()> {
        let approval =
            self.get_approval(approval_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "approval",
                    id: approval_id.to_string(),
                })?;
        self.ensure_owned(&approval.run_id).await?;
        let id = approval_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        self.store.revoke_tool_approval(id, reason).await
    }

    async fn create_tool_approval(
        &self,
        approval: &ApprovalRow,
        checkpoint_json: &str,
    ) -> Result<()> {
        self.ensure_owned(&approval.run_id).await?;
        create_tool_approval(&self.store, approval, checkpoint_json).await
    }
}

async fn create_tool_approval(
    store: &Store,
    approval: &ApprovalRow,
    checkpoint_json: &str,
) -> Result<()> {
    let parse_error =
        |error: phoenix_core::ids::IdParseError| PhoenixError::Invalid(error.to_string());
    let id: ApprovalId = approval.id.parse().map_err(parse_error)?;
    let run_id: RunId = approval.run_id.parse().map_err(parse_error)?;
    let thread_id: ThreadId = approval
        .thread_id
        .as_deref()
        .ok_or_else(|| PhoenixError::Invalid("approval thread id is required".into()))?
        .parse()
        .map_err(parse_error)?;
    store
        .create_tool_approval(
            id,
            run_id,
            thread_id,
            approval
                .call_id
                .as_deref()
                .ok_or_else(|| PhoenixError::Invalid("approval call id is required".into()))?,
            &approval.tool,
            approval.args_json.as_deref().unwrap_or("{}"),
            approval.argument_digest.as_deref().unwrap_or_default(),
            &approval.risk,
            approval.reason.as_deref().unwrap_or_default(),
            approval
                .expires_at
                .as_deref()
                .ok_or_else(|| PhoenixError::Invalid("approval expiry is required".into()))?,
            checkpoint_json,
        )
        .await
        .map(|_| ())
}
