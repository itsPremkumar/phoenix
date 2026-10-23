//! Backend-neutral persistence contract for approvals.

use async_trait::async_trait;
use phoenix_core::{ApprovalId, PhoenixError, Result, RunId};
use std::sync::Arc;

use crate::{ApprovalRow, Store};

fn parse_approval_id(id: &str) -> Result<ApprovalId> {
    id.parse()
        .map_err(|error: phoenix_core::ids::IdParseError| PhoenixError::Invalid(error.to_string()))
}

fn parse_run_id(id: &str) -> Result<RunId> {
    id.parse()
        .map_err(|error: phoenix_core::ids::IdParseError| PhoenixError::Invalid(error.to_string()))
}

#[async_trait]
pub trait ApprovalRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository>;

    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()>;
    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>>;
    async fn get_approval_for_call(&self, run_id: &str, call_id: &str) -> Result<Option<ApprovalRow>>;
    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>>;
    async fn consume_tool_approval(&self, approval_id: &str) -> Result<bool>;
    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool>;
    async fn create_tool_approval(&self, approval: &ApprovalRow) -> Result<()>;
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
        Store::insert_approval(self, approval).await
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>> {
        Store::get_approval(self, parse_approval_id(id)?).await
    }

    async fn get_approval_for_call(&self, run_id: &str, call_id: &str) -> Result<Option<ApprovalRow>> {
        Store::get_approval_for_call(self, &parse_run_id(run_id)?, call_id).await
    }

    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        Store::list_pending_approvals(self, limit).await
    }

    async fn consume_tool_approval(&self, approval_id: &str) -> Result<bool> {
        Store::consume_tool_approval(self, parse_approval_id(approval_id)?)
            .await
            .map(|_| true)
    }

    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool> {
        Store::expire_tool_approval(self, parse_approval_id(approval_id)?).await
    }

    async fn create_tool_approval(&self, approval: &ApprovalRow) -> Result<()> {
        let thread_id: phoenix_core::ThreadId = approval
            .thread_id
            .as_deref()
            .unwrap_or_default()
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        Store::create_tool_approval(
            self,
            parse_approval_id(&approval.id)?,
            parse_run_id(&approval.run_id)?,
            thread_id,
            approval.call_id.as_deref().unwrap_or_default(),
            &approval.tool,
            approval.args_json.as_deref().unwrap_or("{}"),
            approval.argument_digest.as_deref().unwrap_or_default(),
            &approval.risk,
            approval.reason.as_deref().unwrap_or_default(),
            approval.expires_at.as_deref().unwrap_or_default(),
            "",
        )
        .await
        .map(|_| ())
    }
}

struct ScopedSqliteApprovalRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteApprovalRepository {
    async fn ensure_owned(&self, run_id: &str) -> Result<()> {
        match self.store.resource_owner(crate::OwnedResource::Runs, run_id).await? {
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
        self.store.insert_approval(approval).await
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>> {
        let approval = self.store.get_approval(parse_approval_id(id)?).await?;
        if let Some(ref a) = approval {
            match self.store.resource_owner(crate::OwnedResource::Runs, &a.run_id).await? {
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                    Ok(approval)
                }
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    async fn get_approval_for_call(&self, run_id: &str, call_id: &str) -> Result<Option<ApprovalRow>> {
        self.ensure_owned(run_id).await?;
        self.store
            .get_approval_for_call(&parse_run_id(run_id)?, call_id)
            .await
    }

    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        let all = self.store.list_pending_approvals(limit * 2).await?;
        let mut result = Vec::new();
        for a in all {
            if matches!(
                self.store
                    .resource_owner(crate::OwnedResource::Runs, &a.run_id)
                    .await?,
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

    async fn consume_tool_approval(&self, approval_id: &str) -> Result<bool> {
        let approval = self.store.get_approval(parse_approval_id(approval_id)?).await?;
        if let Some(a) = approval {
            self.ensure_owned(&a.run_id).await?;
        }
        self.store
            .consume_tool_approval(parse_approval_id(approval_id)?)
            .await
            .map(|_| true)
    }

    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool> {
        let approval = self.store.get_approval(parse_approval_id(approval_id)?).await?;
        if let Some(a) = approval {
            self.ensure_owned(&a.run_id).await?;
        }
        self.store
            .expire_tool_approval(parse_approval_id(approval_id)?)
            .await
    }

    async fn create_tool_approval(&self, approval: &ApprovalRow) -> Result<()> {
        self.ensure_owned(&approval.run_id).await?;
        ApprovalRepository::create_tool_approval(&self.store, approval).await
    }
}
