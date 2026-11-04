use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result};

/// Reinforcement pass: records with a high access/acceptance signal are promoted
/// (e.g. copied into a faster cache tier). Here we count and report; the actual
/// promotion hook is wired by the cache representation.
pub struct ReinforcementProcess {
    backend: Arc<SurrealDbBackend>,
}

impl ReinforcementProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for ReinforcementProcess {
    fn name(&self) -> &'static str {
        "reinforcement"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT id FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND state = 'active' \
                 AND confidence >= 0.9 LIMIT 1000",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let ids: Vec<String> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let mut report = LifecycleReport::default();
        report.processed = ids.len() as u64;
        report.notes.push(format!("reinforced {} high-confidence records", ids.len()));
        Ok(report)
    }
}
