//! Cognitive memory data, independent of a storage engine.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Episodic,
    Semantic,
    Procedural,
    Working,
    Prospective,
}

impl Tier {
    pub const ALL: &'static [Self] = &[
        Self::Episodic,
        Self::Semantic,
        Self::Procedural,
        Self::Working,
        Self::Prospective,
    ];
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Episodic => "episodic",
            Self::Semantic => "semantic",
            Self::Procedural => "procedural",
            Self::Working => "working",
            Self::Prospective => "prospective",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|tier| tier.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodicRow {
    pub id: String,
    pub scope: String,
    pub trace: String,
    pub content: String,
    pub outcome: Option<String>,
    pub strength: f64,
    pub sources: String,
    pub created_at: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: Option<String>,
    pub object: Option<String>,
    pub content: String,
    pub state: String,
    pub confidence: f64,
    pub superseded_by: Option<String>,
    pub sources: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticConflictRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: String,
    pub record_a: String,
    pub record_b: String,
    pub detail: String,
    pub outcome: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProceduralRow {
    pub id: String,
    pub scope: String,
    pub skill_id: String,
    pub title: String,
    pub steps: String,
    pub success_count: i64,
    pub failure_count: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingRow {
    pub id: String,
    pub scope: String,
    pub task_id: String,
    pub key: String,
    pub value: String,
    pub created_at: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProspectiveRow {
    pub id: String,
    pub scope: String,
    pub intent: String,
    pub state: String,
    pub trigger: String,
    pub due_at: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}
