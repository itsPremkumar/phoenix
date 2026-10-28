//! Backend-neutral goal contract and integrity operations.

use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use std::sync::Arc;

use crate::{GoalAssessment, GoalAssessmentIteration, GoalContract, GoalIntegrity, Store};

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

    /// Create a versioned measurable assessment. This advanced feature is SurrealDB-only.
    async fn create_goal_assessment(
        &self,
        _goal_id: GoalId,
        _name: &str,
        _metric: &str,
        _direction: &str,
        _baseline: f64,
        _target: f64,
        _tolerance: f64,
        _min_improvement: f64,
        _max_iterations: u32,
        _patience: u32,
    ) -> Result<GoalAssessment> {
        Err(PhoenixError::Storage(
            "goal assessments require the SurrealDB repository".into(),
        ))
    }

    async fn list_goal_assessments(&self, _goal_id: GoalId) -> Result<Vec<GoalAssessment>> {
        Err(PhoenixError::Storage(
            "goal assessments require the SurrealDB repository".into(),
        ))
    }

    async fn goal_assessment_belongs_to(
        &self,
        _goal_id: GoalId,
        _assessment_id: &str,
    ) -> Result<bool> {
        Err(PhoenixError::Storage(
            "goal assessments require the SurrealDB repository".into(),
        ))
    }

    async fn record_goal_assessment_iteration(
        &self,
        _assessment_id: &str,
        _value: f64,
        _evidence: &serde_json::Value,
    ) -> Result<GoalAssessmentIteration> {
        Err(PhoenixError::Storage(
            "goal assessments require the SurrealDB repository".into(),
        ))
    }

    async fn list_goal_assessment_iterations(
        &self,
        _assessment_id: &str,
        _limit: usize,
    ) -> Result<Vec<GoalAssessmentIteration>> {
        Err(PhoenixError::Storage(
            "goal assessments require the SurrealDB repository".into(),
        ))
    }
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
