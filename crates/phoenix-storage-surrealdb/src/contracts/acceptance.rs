//! Goal acceptance, assessment, durable job, and delivery record types.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAssessment {
    pub id: String,
    pub goal_id: String,
    pub name: String,
    pub metric: String,
    pub direction: String,
    pub baseline: f64,
    pub target: f64,
    pub tolerance: f64,
    pub min_improvement: f64,
    pub max_iterations: u32,
    pub patience: u32,
    pub iteration_count: u32,
    pub stale_iterations: u32,
    pub best_value: f64,
    pub state: String,
    pub stop_reason: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAssessmentIteration {
    pub id: String,
    pub assessment_id: String,
    pub sequence: u32,
    pub value: f64,
    pub improved: bool,
    pub best_value: f64,
    pub state: String,
    pub stop_reason: Option<String>,
    pub evidence: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalContract {
    pub id: String,
    pub goal_id: String,
    pub criteria: String,
    pub verification: Option<String>,
    pub state: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub detail: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub id: String,
    pub run_id: String,
    pub kind: String,
    pub target: Option<String>,
    pub detail: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalIntegrity {
    pub goal_id: String,
    pub met: Vec<String>,
    pub unmet: Vec<String>,
    pub tasks_without_result: Vec<String>,
    pub complete: bool,
}

#[async_trait::async_trait]
pub trait JobRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn JobRepository>;
    async fn create(
        &self,
        kind: &str,
        run_id: Option<phoenix_core::RunId>,
        thread_id: Option<phoenix_core::ThreadId>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<Job>;
    async fn set_state(
        &self,
        id: &str,
        state: &str,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool>;
    async fn list(&self, state: Option<&str>, limit: usize) -> phoenix_core::Result<Vec<Job>>;
    /// Returns the existing receipt and `true` on a repeated run/kind identity.
    async fn record_delivery(
        &self,
        run_id: phoenix_core::RunId,
        kind: &str,
        target: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<(Delivery, bool)>;
    async fn deliveries(&self, run_id: phoenix_core::RunId) -> phoenix_core::Result<Vec<Delivery>>;
}
