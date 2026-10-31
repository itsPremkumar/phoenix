//! Recovered backend-neutral contracts; no database implementation.

use crate::{RoutingDecision, RoutingDecisionRow};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait RoutingRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RoutingRepository>;
    async fn record_routing_decision(&self, decision: RoutingDecision) -> Result<String>;
    async fn list_routing_decisions(&self, limit: usize) -> Result<Vec<RoutingDecisionRow>>;
}
