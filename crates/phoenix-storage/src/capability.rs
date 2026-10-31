//! Recovered backend-neutral contracts; no database implementation.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProfileRow {
    pub bot_name: String,
    pub capabilities: String,
    pub calibration: String,
    pub version: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityRecordRow {
    pub id: String,
    pub bot_name: String,
    pub capability: String,
    pub status: String,
    pub score: f64,
    pub samples: i64,
    pub detail: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityCompositionRow {
    pub id: String,
    pub name: String,
    pub members: String,
    pub intent: Option<String>,
    pub state: String,
    pub created_at: String,
}
