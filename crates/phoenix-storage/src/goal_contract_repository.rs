//! Backend-neutral goal contract and integrity operations.

use async_trait::async_trait;
use phoenix_core::{GoalId, Result};
use std::sync::Arc;

use crate::{GoalContract, GoalIntegrity, Store};

#[async_trait]
pub trait GoalContractRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalContractRepository>;
    async fn set_goal_contract(
        &self,
        goal_id: GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> Result<GoalContract>;
    async fn list_goal_contracts(&self, goal_id: GoalId) -> Result<Vec<GoalContract>>;
    async fn check_goal_integrity(&self, goal_id: GoalId) -> Result<GoalIntegrity>;
}

#[async_trait]
impl GoalContractRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn GoalContractRepository> {
        Arc::new(self.clone())
    }

    async fn set_goal_contract(
        &self,
        goal_id: GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> Result<GoalContract> {
        Store::set_goal_contract(self, goal_id, criteria, verification).await
    }

    async fn list_goal_contracts(&self, goal_id: GoalId) -> Result<Vec<GoalContract>> {
        Store::list_goal_contracts(self, goal_id).await
    }

    async fn check_goal_integrity(&self, goal_id: GoalId) -> Result<GoalIntegrity> {
        Store::check_goal_integrity(self, goal_id).await
    }
}
