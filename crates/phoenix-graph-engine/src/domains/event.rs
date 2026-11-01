//! Event Graph Domain (EvG) Specification.
//!
//! Models what changed and why: Events, Triggers, Rule Evaluations, and Autonomous Actions.
//! Tracks causal chains and correlation across heterogeneous event streams.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub id: String,
    pub source_id: String,
    pub event_type: String,
    pub occurrence_time: DateTime<Utc>,
    pub ingested_time: DateTime<Utc>,
    pub correlation_id: String,
    pub causation_id: Option<String>,
    pub idempotency_key: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerNode {
    pub id: String,
    pub event_id: String,
    pub trigger_pattern: String,
    pub evaluated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleEvaluationNode {
    pub id: String,
    pub trigger_id: String,
    pub rule_name: String,
    pub matched: bool,
    pub resulting_action_type: Option<String>,
    pub evaluated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionOutcomeNode {
    pub id: String,
    pub evaluation_id: String,
    pub action_type: String,
    pub success: bool,
    pub ticket_id: Option<String>,
    pub details: Value,
    pub completed_at: DateTime<Utc>,
}
