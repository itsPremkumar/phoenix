//! The sentinel: the memory subsystem repairing itself.
//!
//! A memory store that has been running for a while accumulates damage that no
//! single request notices: a record whose content changed but whose index entry
//! did not, a vector written by a model that is no longer configured, an index
//! entry for a record that was deleted, a working-memory slot that was never
//! cleared, an experience that stopped working.
//!
//! The sentinel finds that damage and repairs it. It is deliberately conservative:
//! every repair is either a rebuild of something derived (the index, the vectors)
//! or a mark of something that has expired (a record, an experience). It never
//! invents a record and it never deletes one that is still live.

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::epistemic::EpistemicService;
use crate::policy::MemoryState;
use crate::retrieval::HashingEmbedder;
use crate::service::MemoryService;
use crate::types::MemoryType;

/// What one repair pass found and fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairReport {
    /// The full-text entries that were rebuilt.
    pub index_entries_rebuilt: usize,
    /// The index entries that had no record behind them.
    pub index_entries_removed: usize,
    /// The records whose vector was rebuilt.
    pub vectors_rebuilt: usize,
    /// The records whose vector came from a model that is no longer configured.
    ///
    /// They are reported rather than replaced: a real provider's vector is very
    /// likely better than the local fallback's, and swapping it would lose quality in
    /// the name of repairing it.
    pub vectors_stale: usize,
    /// The records that were marked expired.
    pub records_expired: usize,
    /// The working-memory slots that were cleared.
    pub working_cleared: usize,
    /// The experiences that were retired.
    pub experiences_retired: usize,
    /// The records that were still live but had no index entry.
    pub records_missing_from_index: usize,
}

impl RepairReport {
    /// Whether the pass found anything to do.
    pub fn is_clean(&self) -> bool {
        self.index_entries_rebuilt == 0
            && self.index_entries_removed == 0
            && self.vectors_rebuilt == 0
            && self.vectors_stale == 0
            && self.records_expired == 0
            && self.working_cleared == 0
            && self.experiences_retired == 0
    }

    /// A one-line summary for the log.
    pub fn summary(&self) -> String {
        if self.is_clean() {
            return "the memory store is whole".to_string();
        }
        format!(
            "{} index entr(ies) rebuilt, {} orphaned removed, {} vector(s) rebuilt, \
             {} vector(s) left from a retired model, {} record(s) expired, \
             {} working slot(s) cleared, {} experience(s) retired",
            self.index_entries_rebuilt,
            self.index_entries_removed,
            self.vectors_rebuilt,
            self.vectors_stale,
            self.records_expired,
            self.working_cleared,
            self.experiences_retired,
        )
    }
}

/// Repairs the memory store.
#[derive(Clone)]
pub struct Sentinel {
    service: MemoryService,
}

impl Sentinel {
    pub fn new(service: MemoryService) -> Self {
        Sentinel { service }
    }

    /// Find and repair the damage in one scope.
    ///
    /// The pass is safe to run at any time: it never removes a live record, and
    /// every write it makes is a rebuild of something that was derived from the
    /// records themselves.
    pub async fn repair(&self, scope: &str) -> Result<RepairReport> {
        let mut report = RepairReport::default();

        // The full-text index. A record whose content changed without its index
        // entry being rewritten cannot be found by keyword, and an entry for a
        // deleted record is a hole in the other direction.
        let health = self.service.store().memory_health(scope).await?;
        report.records_missing_from_index = health.missing_from_index;
        if health.missing_from_index > 0 {
            // The repair is *targeted*: the records that lost their entry are
            // re-indexed one by one, and the whole index is only rebuilt when the
            // targeted repair does not close the gap.
            let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
                scope: Some(scope.to_string()),
                state: Some(MemoryState::Active.as_str().to_string()),
                ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
            };
            let records = self
                .service
                .store()
                .list_memory_records(&filter, 5_000)
                .await?;
            for record in records {
                if self
                    .service
                    .store()
                    .reindex_memory_record(&record.id)
                    .await
                    .unwrap_or(false)
                {
                    report.index_entries_rebuilt += 1;
                }
            }
            let after = self.service.store().memory_health(scope).await?;
            if after.missing_from_index > 0 {
                report.index_entries_rebuilt = self.service.store().rebuild_memory_fts().await?;
            }
        }
        if health.orphaned_index > 0 {
            report.index_entries_removed = health.orphaned_index;
            let _ = self.service.store().rebuild_memory_fts().await?;
        }

        // The vectors. A record whose vector was written by a model that is no
        // longer configured is retrievable by keyword but not by meaning, and the
        // half of retrieval that is silently missing is the half nobody notices.
        let embedder = self.service.embedder();
        if let Some(embedder) = embedder {
            let current = embedder.model_name();
            let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
                scope: Some(scope.to_string()),
                state: Some(crate::policy::MemoryState::Active.as_str().to_string()),
                ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
            };
            let records = self
                .service
                .store()
                .list_memory_records(&filter, 5_000)
                .await?;
            for record in records {
                let missing = record.embedding.is_none();
                let different_model = record
                    .embedding_model
                    .as_deref()
                    .is_some_and(|model| model != current);
                // A vector from a different model is left alone: it is very likely
                // better than the local fallback's, and replacing it would lose
                // quality in the name of repairing it. It is reported instead.
                if different_model {
                    report.vectors_stale += 1;
                    continue;
                }
                if !missing {
                    continue;
                }
                if let Ok(vector) = embedder.embed(&record.content).await {
                    if !vector.is_empty() {
                        let _ = self
                            .service
                            .store()
                            .set_memory_record_embedding(&record.id, &vector, current)
                            .await;
                        report.vectors_rebuilt += 1;
                    }
                }
            }
        }

        // The records that outlived their window.
        report.records_expired = self.service.store().expire_memory_records().await?;

        // The working memory that was never cleared. Working memory is short-lived
        // by definition; a slot that outlives its task is a stale instruction.
        report.working_cleared = self.clear_stale_working(scope).await?;

        // The experiences that stopped working.
        let epistemic = EpistemicService::new(self.service.clone());
        report.experiences_retired = epistemic.maintain(scope).await?;

        Ok(report)
    }

    /// Clear the working-memory slots that have expired.
    async fn clear_stale_working(&self, scope: &str) -> Result<usize> {
        let now = chrono::Utc::now();
        let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
            kind: Some(MemoryType::Working.as_str().to_string()),
            scope: Some(scope.to_string()),
            state: Some(MemoryState::Active.as_str().to_string()),
            ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
        };
        let records = self
            .service
            .store()
            .list_memory_records(&filter, 1_000)
            .await?;
        let mut cleared = 0usize;
        for record in records {
            let expired = record
                .expires_at
                .as_deref()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .is_some_and(|value| value.with_timezone(&chrono::Utc) <= now);
            if !expired {
                continue;
            }
            if self
                .service
                .invalidate(&record.id, crate::policy::MemoryState::Expired)
                .await
                .unwrap_or(false)
            {
                cleared += 1;
            }
        }
        Ok(cleared)
    }
}

impl crate::MemoryServiceBinding for Sentinel {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

/// The embedder the sentinel uses when the service has none.
///
/// A store with no embedder still has a vector index, written by a local embedder at
/// some earlier point. Re-embedding with the same local embedder restores it.
pub fn local_embedder() -> HashingEmbedder {
    HashingEmbedder::default()
}
