use crate::{GoalAssessment, GoalAssessmentIteration, GoalContract, GoalIntegrity};
use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use std::sync::Arc;

/// Measurable assessment definition attached to a goal contract.
#[derive(Debug, Clone)]
pub struct GoalAssessmentSpec<'a> {
    pub goal_id: GoalId,
    pub name: &'a str,
    pub metric: &'a str,
    pub direction: &'a str,
    pub baseline: f64,
    pub target: f64,
    pub tolerance: f64,
    pub min_improvement: f64,
    pub max_iterations: u32,
    pub patience: u32,
}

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
    async fn create_goal_assessment(
        &self,
        _spec: GoalAssessmentSpec<'_>,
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
