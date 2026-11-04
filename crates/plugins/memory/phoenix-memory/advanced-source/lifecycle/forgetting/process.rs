use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result};

/// Hard-forget pass: any `expired`/`forgotten` record has its derived vectors,
/// relations and traces purged, then the record is removed.
pub struct ForgettingProcess {
    backend: Arc<SurrealDbBackend>,
}

impl ForgettingProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for ForgettingProcess {
    fn name(&self) -> &'static str {
        "forgetting"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT id FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND (state = 'expired' OR state = 'forgotten')",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let ids: Vec<String> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        for id in &ids {
            self.backend.forget(ctx, id).await?;
        }
        let mut report = LifecycleReport::default();
        report.changed = ids.len() as u64;
        report.notes.push(format!("purged {} forgotten/expired records + derived artifacts", ids.len()));
        Ok(report)
    }
}
