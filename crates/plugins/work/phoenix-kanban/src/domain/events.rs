//! Kanban Event domain model.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardEvent {
    pub id: String,
    pub event_type: String,
    pub card_id: Option<String>,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub actor: String,
    pub message: String,
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

impl BoardEvent {
    pub fn new(
        event_type: impl Into<String>,
        actor: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: format!("evt-{}", uuid::Uuid::new_v4()),
            event_type: event_type.into(),
            card_id: None,
            from_status: None,
            to_status: None,
            actor: actor.into(),
            message: message.into(),
            payload: serde_json::json!({}),
            timestamp: Utc::now(),
        }
    }

    pub fn for_card(
        event_type: impl Into<String>,
        card_id: impl Into<String>,
        actor: impl Into<String>,
        from: Option<String>,
        to: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: format!("evt-{}", uuid::Uuid::new_v4()),
            event_type: event_type.into(),
            card_id: Some(card_id.into()),
            from_status: from,
            to_status: to,
            actor: actor.into(),
            message: message.into(),
            payload: serde_json::json!({}),
            timestamp: Utc::now(),
        }
    }
}


/// One point-in-time reading of a board's column counts.
///
/// Snapshots are taken on every board mutation, so flow (lead time, column
/// ageing, throughput) can be charted from history instead of guessed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub id: String,
    pub board_id: String,
    pub taken_at: DateTime<Utc>,
    /// column name -> card count at that moment.
    pub counts: std::collections::BTreeMap<String, usize>,
}
