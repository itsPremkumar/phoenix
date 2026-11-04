//! Standard Phoenix Event Envelope.
//!
//! Wraps raw events from SurrealDB changefeeds, webhooks, and local watchers
//! into a strongly-typed, traceable, and idempotent structure.

use chrono::{DateTime, Utc};
use phoenix_core::RiskLevel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventActor {
    pub actor_type: String, // 'user' | 'agent' | 'system' | 'connector'
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoenixEventEnvelope {
    pub event_id: String,
    pub event_type: String,
    pub schema_version: u32,
    pub occurred_at: DateTime<Utc>,
    pub ingested_at: DateTime<Utc>,
    pub workspace_id: String,
    pub source_plugin: String,
    pub actor: EventActor,
    pub correlation_id: Option<String>,
    pub causation_id: Option<String>,
    pub idempotency_key: String,
    pub sensitivity: RiskLevel,
    pub payload: Value,
}

impl PhoenixEventEnvelope {
    pub fn new(
        event_type: impl Into<String>,
        workspace_id: impl Into<String>,
        source_plugin: impl Into<String>,
        actor_id: impl Into<String>,
        idempotency_key: impl Into<String>,
        payload: Value,
    ) -> Self {
        let now = Utc::now();
        Self {
            event_id: format!("evt_{}", uuid::Uuid::now_v7()),
            event_type: event_type.into(),
            schema_version: 1,
            occurred_at: now,
            ingested_at: now,
            workspace_id: workspace_id.into(),
            source_plugin: source_plugin.into(),
            actor: EventActor {
                actor_type: "system".into(),
                id: actor_id.into(),
            },
            correlation_id: None,
            causation_id: None,
            idempotency_key: idempotency_key.into(),
            sensitivity: RiskLevel::ReadOnly,
            payload,
        }
    }
}
