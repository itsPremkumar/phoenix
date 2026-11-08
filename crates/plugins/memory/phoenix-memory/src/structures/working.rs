//! Working memory (plan W1.1): one rolling context snapshot per owner/thread.
//!
//! The snapshot lives in the canonical substrate as `category = context`, with
//! the thread id in `about`. Replacing it creates a tri-temporal successor;
//! reading it excludes expired snapshots. This adapter owns no durable state.

use crate::lifecycle_jobs::{
    is_valid_at, JobResult, MemoryRecord, RecordSelector, RememberRequest, Substrate,
    SubstrateCategory, SubstratePillar,
};
use crate::lifecycle_jobs::{states, storage_error};

/// Rolling per-thread context over the canonical memory substrate.
#[derive(Clone)]
pub struct WorkingMemory {
    substrate: Substrate,
}

impl WorkingMemory {
    /// Build the strategy over a shared substrate handle.
    pub fn new(substrate: Substrate) -> Self {
        Self { substrate }
    }

    /// Save a new context snapshot, superseding the latest active snapshot for
    /// this owner/thread. `valid_until` is optional RFC3339 session expiry.
    pub async fn replace(
        &self,
        owner: &str,
        workspace: &str,
        thread_id: &str,
        content: &str,
        valid_until: Option<String>,
    ) -> JobResult<String> {
        if owner.trim().is_empty() || thread_id.trim().is_empty() || content.trim().is_empty() {
            return Err(storage_error(
                "working memory requires an owner, thread id, and non-empty context",
            ));
        }
        let mut selector = RecordSelector::active(owner, workspace)
            .with_category(SubstrateCategory::Context)
            .with_about(thread_id)
            .with_limit(256);
        selector.project.clear();
        let mut prior = self.substrate.active_records(&selector).await?;
        prior.sort_by(|left, right| left.created_at.cmp(&right.created_at));

        let mut request = RememberRequest::new(owner, workspace, content);
        request.category = Some(SubstrateCategory::Context);
        request.pillar = Some(SubstratePillar::Experiential);
        request.about = Some(thread_id.to_string());
        request.source_kind = Some("turn".to_string());
        request.valid_until = valid_until;

        let new_id = if let Some(latest) = prior.last() {
            self.substrate.supersede(&latest.id, &request).await?
        } else {
            self.substrate.remember(&request).await?
        };

        // Repair duplicate active snapshots left by a prior interrupted writer.
        for duplicate in prior.iter().take(prior.len().saturating_sub(1)) {
            self.substrate
                .close_record(
                    &duplicate.id,
                    Some(&new_id),
                    &crate::lifecycle_jobs::now_rfc3339(),
                )
                .await?;
        }
        Ok(new_id)
    }

    /// Read the latest active, unexpired context snapshot for one thread.
    pub async fn latest(
        &self,
        owner: &str,
        workspace: &str,
        thread_id: &str,
        now: &str,
    ) -> JobResult<Option<MemoryRecord>> {
        if owner.trim().is_empty() || thread_id.trim().is_empty() {
            return Err(storage_error(
                "working memory lookup requires an owner and thread id",
            ));
        }
        let mut selector = RecordSelector::active(owner, workspace)
            .with_category(SubstrateCategory::Context)
            .with_about(thread_id)
            .with_limit(256);
        selector.project.clear();
        let mut records = self.substrate.active_records(&selector).await?;
        records.retain(|record| {
            let valid_from = (!record.valid_from.is_empty()).then_some(record.valid_from.as_str());
            record.state == states::ACTIVE
                && is_valid_at(
                    valid_from,
                    record.valid_until.as_deref(),
                    now,
                )
        });
        records.sort_by(|left, right| left.created_at.cmp(&right.created_at));
        Ok(records.pop())
    }
}
