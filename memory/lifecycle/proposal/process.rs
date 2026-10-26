use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result};

/// Lists pending proposals so a reviewer can apply or refuse each one. Applying a
/// proposal (turning `Proposed` → `Active`) is a separate, deliberate call.
pub struct ProposalProcess {
    backend: Arc<SurrealDbBackend>,
}

impl ProposalProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for ProposalProcess {
    fn name(&self) -> &'static str {
        "proposal"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT id, content FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND state = 'proposed'",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let pending: Vec<serde_json::Value> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let mut report = LifecycleReport::default();
        report.proposals = pending.len() as u64;
        report.notes.push(format!("{} proposals awaiting review", pending.len()));
        Ok(report)
    }
}
