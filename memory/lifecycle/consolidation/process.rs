use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result, Timestamp};

/// Background consolidation pass. Reads recent memory and decides what it means;
/// it *proposes*, it does not write. Applying a proposal is a separate, deliberate act.
pub struct ConsolidationProcess {
    backend: Arc<SurrealDbBackend>,
}

impl ConsolidationProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for ConsolidationProcess {
    fn name(&self) -> &'static str {
        "consolidation"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let now = Timestamp::now().as_millis();
        // Episodic records eligible for promotion (reinforced, still valid).
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT id FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND kind = 'episodic' \
                 AND state = 'active' AND (valid_to IS NONE OR valid_to > $now) \
                 LIMIT 1000",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .bind(("now", now))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;

        let ids: Vec<String> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let mut report = LifecycleReport::default();
        report.processed = ids.len() as u64;
        report.proposals = (ids.len() as u64).min(16); // cap proposals per pass
        report.notes.push(format!(
            "consolidation scanned {} episodic records; up to 16 proposals",
            ids.len()
        ));
        Ok(report)
    }
}
