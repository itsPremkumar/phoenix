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
    /// The board this event belongs to.
    ///
    /// Events written before the field existed decode as an empty string and
    /// are therefore not shown on any board-specific stream or event log; a
    /// board stream never mixes in another board's activity.
    #[serde(default)]
    pub board_id: String,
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
            board_id: String::new(),
            timestamp: Utc::now(),
        }
    }

    /// Attach the event to the board whose activity produced it.
    pub fn with_board(mut self, board_id: impl Into<String>) -> Self {
        self.board_id = board_id.into();
        self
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
            board_id: String::new(),
            timestamp: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub id: String,
    pub board_id: String,
    pub taken_at: DateTime<Utc>,
    pub counts: std::collections::BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecurringCardDef {
    pub id: String,
    pub board_id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub assignee: Option<String>,
    pub trigger: serde_json::Value,
    #[serde(default)]
    pub last_instantiated: Option<String>,
    #[serde(default)]
    pub created_by: String,
}
