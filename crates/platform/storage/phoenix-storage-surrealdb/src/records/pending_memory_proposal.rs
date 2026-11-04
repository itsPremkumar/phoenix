//! Canonical persisted payload for approval-gated memory proposals.

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PendingMemoryProposal {
    pub id: String,
    pub kind: String,
    pub scope: String,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub confidence: f64,
    pub salience: f64,
    pub reason: String,
    pub created_at: String,
}
