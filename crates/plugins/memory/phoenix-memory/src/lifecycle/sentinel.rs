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
        report.records_missing_from_index = health.missing_from_index;
        if health.missing_from_index > 0 {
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
