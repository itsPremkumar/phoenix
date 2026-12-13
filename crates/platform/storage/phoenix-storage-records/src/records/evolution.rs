#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionExperimentRow {
    pub id: String,
    pub target_kind: String,
    pub target_name: String,
    pub status: String,
    pub stage: String,
    pub iteration: i64,
    pub config_json: String,
    pub dataset_source: Option<String>,
    pub baseline_score: Option<f64>,
    pub best_score: Option<f64>,
    pub owner_id: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionCandidateRow {
    pub id: String,
    pub experiment_id: String,
    pub iteration: i64,
    pub target_kind: String,
    pub target_name: String,
    pub body: String,
    pub parent_id: Option<String>,
    pub state: String,
    pub score_json: Option<String>,
    pub composite: Option<f64>,
    pub constraints_json: String,
    pub rejection_reason: Option<String>,
    pub rationale: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionEvaluationRow {
    pub id: String,
    pub experiment_id: String,
    pub candidate_id: Option<String>,
    pub dataset_name: String,
    pub split: String,
    pub examples: i64,
    pub score: f64,
    pub metrics_json: String,
    pub report_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionVersionRow {
    pub id: String,
    pub target_kind: String,
    pub target_name: String,
    pub version: i64,
    pub body: String,
    pub live: bool,
    pub source_candidate_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionDecisionRow {
    pub id: String,
    pub experiment_id: String,
    pub candidate_id: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub decided_by: Option<String>,
    /// RBAC role of the authenticated actor at decision time (0116).
    pub actor_role: Option<String>,
    /// The live version the actor observed when deciding; 0 means none (0116).
    pub baseline_version: Option<i64>,
    /// SHA-256 of the candidate content the decision was made about (0116).
    pub candidate_digest: Option<String>,
    /// The live version produced by the decision, when it changed one (0116).
    pub result_version: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionExampleRow {
    pub id: String,
    pub experiment_id: String,
    pub dataset_name: String,
    pub split: String,
    pub source: String,
    pub task_input: String,
    pub expected_behavior: String,
    pub created_at: String,
}
