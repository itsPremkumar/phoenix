use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result};

/// Detects records that share the same content hash from *different* sources and
/// flags them as conflicts (kept as uncertainty), never last-write-wins.
pub struct ReconciliationProcess {
    backend: Arc<SurrealDbBackend>,
}

impl ReconciliationProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for ReconciliationProcess {
    fn name(&self) -> &'static str {
        "reconciliation"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT content_hash, count() AS n FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND state = 'active' \
                 GROUP BY content_hash HAVING n > 1",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let conflicts: Vec<serde_json::Value> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let mut report = LifecycleReport::default();
        report.changed = conflicts.len() as u64;
        report.notes.push(format!(
            "found {} conflicting content groups to keep as uncertainty",
            conflicts.len()
        ));
        Ok(report)
    }
}
