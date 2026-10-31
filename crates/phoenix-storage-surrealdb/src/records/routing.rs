//! Routing candidates, selection rationale, and decision record types.

use phoenix_core::ids::RunId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMethod {
    Deterministic,
    Model,
    Ambiguous,
    Rejected,
}

impl RoutingMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deterministic => "deterministic",
            Self::Model => "model",
            Self::Ambiguous => "ambiguous",
            Self::Rejected => "rejected",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "deterministic" => Self::Deterministic,
            "model" => Self::Model,
            "ambiguous" => Self::Ambiguous,
            "rejected" => Self::Rejected,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingCandidate {
    pub bot_id: String,
    pub bot_name: String,
    pub role: String,
    pub score: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingDecisionRow {
    pub id: String,
    pub run_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub task_digest: String,
    pub required_capabilities: Vec<String>,
    pub candidates: Vec<RoutingCandidate>,
    pub selected_bot_id: Option<String>,
    pub selected_bot_name: Option<String>,
    pub method: RoutingMethod,
    pub reason: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct RoutingDecision {
    pub run_id: Option<RunId>,
    pub parent_run_id: Option<RunId>,
    pub task_digest: String,
    pub required_capabilities: Vec<String>,
    pub candidates: Vec<RoutingCandidate>,
    pub selected_bot_id: Option<String>,
    pub selected_bot_name: Option<String>,
    pub method: RoutingMethod,
    pub reason: Option<String>,
}
