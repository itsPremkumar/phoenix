//! Recovered backend-neutral contracts; no database implementation.

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPrediction {
    pub id: String,
    pub predicted: f64,
    pub outcome: Option<bool>,
    pub run_id: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}
