//! Recovered backend-neutral contracts; no database implementation.

#[derive(Debug, Clone, PartialEq)]
pub struct AffectiveRow {
    pub id: String,
    pub scope: String,
    pub mood: String,
    pub intensity: f64,
    pub reason: Option<String>,
    pub source_kind: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRow {
    pub id: String,
    pub scope: String,
    pub situation: String,
    pub response: String,
    pub outcome: Option<String>,
    pub hits: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
}
