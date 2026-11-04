//! Recorded self-improvement prediction and outcome types.

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPrediction {
    pub id: String,
    pub predicted: f64,
    pub outcome: Option<bool>,
    pub run_id: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}
