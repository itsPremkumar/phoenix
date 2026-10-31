//! Feedback evidence, opportunity records, and durable learning decisions.

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackKind {
    ToolExec,
    UserCorrection,
    ProviderError,
    SelfHeal,
}

impl FeedbackKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FeedbackKind::ToolExec => "tool_exec",
            FeedbackKind::UserCorrection => "user_correction",
            FeedbackKind::ProviderError => "provider_error",
            FeedbackKind::SelfHeal => "self_heal",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "tool_exec" => FeedbackKind::ToolExec,
            "user_correction" => FeedbackKind::UserCorrection,
            "provider_error" => FeedbackKind::ProviderError,
            "self_heal" => FeedbackKind::SelfHeal,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct FeedbackEvent {
    pub id: String,
    pub kind: String,
    pub tool: Option<String>,
    pub success: Option<bool>,
    pub error_kind: Option<String>,
    pub message: Option<String>,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub digest: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedbackStats {
    pub tool_executions: u64,
    pub tool_failures: u64,
    pub user_corrections: u64,
    pub provider_errors: u64,
    pub self_heals: u64,
}

impl FeedbackStats {
    pub fn tool_failure_rate(&self) -> f64 {
        if self.tool_executions == 0 {
            0.0
        } else {
            self.tool_failures as f64 / self.tool_executions as f64
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDecision {
    pub digest: String,
    pub tool: String,
    pub canonical: String,
    pub output: String,
    pub is_error: bool,
    pub saved_tokens: i64,
    pub recorded_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBelief {
    pub key: String,
    pub value: String,
    pub confidence: String,
    pub origin: String,
    pub recorded_at: String,
    pub last_verified: String,
    pub hits: i64,
    pub last_used: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeedbackOpportunity {
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub evidence: Vec<String>,
    pub confidence: f64,
}

pub fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}
