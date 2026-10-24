//! Backend-neutral routing decision persistence.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{RoutingCandidate, RoutingDecision, RoutingDecisionRow, RoutingMethod};

#[async_trait]
pub trait RoutingRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RoutingRepository>;
    async fn record_routing_decision(&self, decision: RoutingDecision) -> Result<String>;
    async fn list_routing_decisions(&self, limit: usize) -> Result<Vec<RoutingDecisionRow>>;
}

#[async_trait]
impl RoutingRepository for crate::Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn RoutingRepository> {
        Arc::new(self.clone())
    }

    async fn record_routing_decision(&self, decision: RoutingDecision) -> Result<String> {
        crate::Store::record_routing_decision(self, decision).await
    }

    async fn list_routing_decisions(&self, limit: usize) -> Result<Vec<RoutingDecisionRow>> {
        crate::Store::list_routing_decisions(self, limit).await
    }
}
