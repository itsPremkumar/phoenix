use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::epistemic::EpistemicService;
use crate::policy::MemoryState;
use crate::retrieval::HashingEmbedder;
use crate::service::MemoryService;
use crate::types::MemoryType;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairReport {
    pub index_entries_rebuilt: usize,
    pub index_entries_removed: usize,
    pub vectors_rebuilt: usize,
    pub vectors_stale: usize,
    pub records_expired: usize,
    pub working_cleared: usize,
    pub experiences_retired: usize,
    pub records_missing_from_index: usize,
}

impl RepairReport {
    pub fn is_clean(&self) -> bool {
        self.index_entries_rebuilt == 0
            && self.index_entries_removed == 0
            && self.records_missing_from_index == 0
            && self.vectors_rebuilt == 0
            && self.vectors_stale == 0
            && self.records_expired == 0
            && self.working_cleared == 0
            && self.experiences_retired == 0
    }

    pub fn summary(&self) -> String {
        if self.is_clean() {
            return "the memory store is whole".to_string();
        }
        format!(
            "{} index entr(ies) rebuilt, {} orphaned removed, \
             {} record(s) still missing from the index, {} vector(s) rebuilt, \
             {} vector(s) left from a retired model, {} record(s) expired, \
             {} working slot(s) cleared, {} experience(s) retired",
            self.index_entries_rebuilt,
            self.index_entries_removed,
            self.records_missing_from_index,
            self.vectors_rebuilt,
            self.vectors_stale,
            self.records_expired,
            self.working_cleared,
            self.experiences_retired,
        )
    }
}

#[derive(Clone)]
pub struct Sentinel {
    service: MemoryService,
}

impl Sentinel {
    pub fn new(service: MemoryService) -> Self {
        Sentinel { service }
    }

    pub async fn repair(&self, scope: &str) -> Result<RepairReport> {
        let mut report = RepairReport::default();

        let health = self.service.store().memory_health(scope).await?;
        let missing_before = health.missing_from_index;
        let orphaned_before = health.orphaned_index;
        if missing_before > 0 {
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
                // The boolean is deliberately not counted here: the health
                // counters below measure what was really repaired, and a
                // record with nothing to index cannot be made findable by
                // rewriting it. A storage failure is not a "nothing to do".
                if let Err(error) = self.service.store().reindex_memory_record(&record.id).await {
                    tracing::error!(
                        record = %record.id,
                        %error,
                        "memory repair could not reindex a record"
                    );
                    return Err(error);
                }
            }
        }
        let missing_now = if missing_before > 0 {
            self.service
                .store()
                .memory_health(scope)
                .await?
                .missing_from_index
        } else {
            missing_before
        };
        if missing_now > 0 || orphaned_before > 0 {
            // One full rebuild is the fallback for a gap the targeted pass
            // left, and it is also what drops orphaned index rows. A rebuild
            // that fails is returned as the error it is, never counted as a
            // repair.
            let repaired = self
                .service
                .store()
                .rebuild_memory_fts()
                .await
                .map_err(|error| {
                    tracing::error!(
                        %error,
                        "memory repair could not rebuild the memory search index"
                    );
                    error
                })?;
            tracing::info!(repaired, "memory repair rebuilt the memory search index");
        }
        let after = self.service.store().memory_health(scope).await?;
        // Count only what the store itself now shows as repaired, never the
        // numbers the pass hoped to repair: a counter clears only when the
        // underlying document or index row really changed.
        report.index_entries_rebuilt = missing_before.saturating_sub(after.missing_from_index);
        report.index_entries_removed = orphaned_before.saturating_sub(after.orphaned_index);
        report.records_missing_from_index = after.missing_from_index;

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
                if different_model {
                    report.vectors_stale += 1;
                    continue;
                }
                if !missing {
                    continue;
                }
                if let Ok(vector) = embedder.embed(&record.content).await {
                    if !vector.is_empty()
                        && self
                            .service
                            .store()
                            .set_memory_record_embedding(&record.id, &vector, current)
                            .await
                            .is_ok()
                    {
                        // Only count a rebuild when the write actually succeeded;
                        // the old code counted a discarded Err as a success.
                        report.vectors_rebuilt += 1;
                    }
                }
            }
        }

        report.records_expired = self.service.store().expire_memory_records().await?;

        report.working_cleared = self.clear_stale_working(scope).await?;

        let epistemic = EpistemicService::new(self.service.clone());
        report.experiences_retired = epistemic.maintain(scope).await?;

        Ok(report)
    }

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

pub fn local_embedder() -> HashingEmbedder {
    HashingEmbedder::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "sentinel-owner";
    const SCOPE: &str = "sentinel-scope";

    /// MEMM-6: the repair claimed index entries were removed while the rebuild
    /// was a no-op, and counted a record as reindexed just because its row
    /// existed. It must count only what the store really repaired and must keep
    /// what it could not repair visible in the report.
    #[tokio::test]
    async fn repair_counts_only_the_index_work_it_really_did() {
        let runtime = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(OWNER)
            .await
            .expect("open the isolated runtime");
        let repositories = runtime.scoped_to(OWNER);
        let engine = repositories.engine.clone();
        // A legacy record whose stored document is empty while its content is
        // present: the computed field is suspended for one write, then the
        // real definition is restored (the 0111 backfill only rewrote
        // documents that contained `NONE`).
        engine
            .execute(
                "DEFINE FIELD OVERWRITE search_text ON memory_item TYPE string;",
            )
            .await
            .expect("suspend the computed document");
        engine
            .execute(
                "CREATE memory_item:legacy CONTENT { record_id: 'legacy', \
                 owner_id: 'sentinel-owner', scope: 'sentinel-scope', memory_type: 'note', \
                 content: 'findable legacy words', search_text: '', \
                 confidence: 0.0, salience: 0.0, importance: 0.0, uncertainty: 0.0, \
                 created_at: time::now(), updated_at: time::now() };",
            )
            .await
            .expect("seed a legacy record with an empty document");
        engine
            .execute(
                "DEFINE FIELD OVERWRITE search_text ON memory_item TYPE string \
                 VALUE string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' '));",
            )
            .await
            .expect("restore the computed document");
        // A record with nothing to index: its document cannot become findable.
        engine
            .execute(
                "CREATE memory_item:unindexable CONTENT { record_id: 'unindexable', \
                 owner_id: 'sentinel-owner', scope: 'sentinel-scope', memory_type: 'note', \
                 content: '', confidence: 0.0, salience: 0.0, importance: 0.0, uncertainty: 0.0, \
                 created_at: time::now(), updated_at: time::now() };",
            )
            .await
            .expect("seed a record with nothing to index");
        // An index row whose record is gone.
        engine
            .execute(
                "CREATE memory_vector CONTENT { record_id: 'orphan-vector', \
                 owner_id: 'sentinel-owner', scope: 'sentinel-scope', \
                 embedding: array::repeat(0.1f, 384), embedding_dim: 384, \
                 updated_at: time::now() };",
            )
            .await
            .expect("seed an orphaned index row");

        let sentinel = Sentinel::new(MemoryService::new(repositories.memory.clone()));
        let report = sentinel.repair(SCOPE).await.expect("the repair pass runs");

        assert_eq!(
            report.index_entries_rebuilt, 1,
            "only the record whose document was really written may be counted"
        );
        assert_eq!(
            report.index_entries_removed, 1,
            "only the orphaned row that was really removed may be counted"
        );
        assert_eq!(
            report.records_missing_from_index, 1,
            "the record with nothing to index stays visible"
        );
        assert!(
            !report.is_clean(),
            "a record left without a document keeps the report unclean"
        );
        let health = repositories
            .memory
            .memory_health(SCOPE)
            .await
            .expect("read memory health");
        assert_eq!(health.missing_from_index, 1);
        assert_eq!(health.orphaned_index, 0);
    }
}

