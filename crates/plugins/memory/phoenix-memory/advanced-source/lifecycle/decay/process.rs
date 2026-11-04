use std::sync::Arc;

use async_trait::async_trait;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{Lifecycle, LifecycleReport, MemoryContext, Result, Timestamp};

/// Applies temporal decay: any active record whose `valid_to` has passed is moved
/// to `expired` (excluded by default recall) rather than deleted.
pub struct DecayProcess {
    backend: Arc<SurrealDbBackend>,
}

impl DecayProcess {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Lifecycle for DecayProcess {
    fn name(&self) -> &'static str {
        "decay"
    }

    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport> {
        let now = Timestamp::now().as_millis();
        let mut res = self
            .backend
            .db()
            .query(
                "UPDATE memory_item SET state = 'expired' \
                 WHERE owner = $owner AND scope = $scope AND state = 'active' \
                 AND valid_to IS NOT NONE AND valid_to <= $now \
                 RETURN BEFORE",
            )
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .bind(("now", now))
            .await
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let changed: Vec<serde_json::Value> = res
            .take(0)
            .map_err(|e| crate::core::MemoryError::Backend(e.to_string()))?;
        let mut report = LifecycleReport::default();
        report.changed = changed.len() as u64;
        report.notes.push(format!("decayed {} expired records", changed.len()));
        Ok(report)
    }
}
