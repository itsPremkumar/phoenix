//! Belief and experience contracts; concrete persistence belongs to SurrealDB.

#[derive(Debug, Clone, PartialEq)]
pub struct BeliefRow {
    pub id: String,
    pub scope: String,
    pub agent_id: Option<String>,
    pub proposition: String,
    pub subject: Option<String>,
    pub confidence: f64,
    pub status: String,
    pub evidence: Vec<String>,
    pub contra_evidence: Vec<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub revised_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExperienceRow {
    pub id: String,
    pub scope: String,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    pub evidence: Vec<String>,
    pub success_count: i64,
    pub failure_count: i64,
    pub min_evidence: i64,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_used_at: Option<String>,
}

impl ExperienceRow {
    pub fn is_usable(&self) -> bool {
        experience_is_applicable(self)
    }
}

/// Advice is applicable only after at least one successful piece of evidence.
pub fn experience_is_applicable(experience: &ExperienceRow) -> bool {
    experience.enabled && experience.success_count >= experience.min_evidence.max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Budget,
    Approval,
    Tool,
    Model,
    Timeout,
    Cancelled,
    Conflict,
    NotFound,
    Unknown,
}

impl FailureKind {
    pub const ALL: &'static [Self] = &[
        Self::Budget,
        Self::Approval,
        Self::Tool,
        Self::Model,
        Self::Timeout,
        Self::Cancelled,
        Self::Conflict,
        Self::NotFound,
        Self::Unknown,
    ];
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Budget => "budget",
            Self::Approval => "approval",
            Self::Tool => "tool",
            Self::Model => "model",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::Conflict => "conflict",
            Self::NotFound => "not_found",
            Self::Unknown => "unknown",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == value)
    }
}
