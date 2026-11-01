//! Agent-to-Agent (A2A) Chat, Collaboration, and Delegation Protocol.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Message payload passed directly between collaborating agents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A2aMessage {
    pub message_id: String,
    pub sender_agent_id: String,
    pub recipient_agent_id: String,
    pub ticket_id: Option<String>,
    pub message_type: A2aMessageType,
    pub payload: Value,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum A2aMessageType {
    /// Peer request to perform a sub-investigation or task.
    DelegationRequest,
    /// Result response from a delegated sub-task.
    DelegationResponse,
    /// Peer consultation or context sharing.
    PeerConsultation,
    /// Notification of state change.
    EventNotification,
}

impl A2aMessage {
    pub fn new_delegation(
        sender: impl Into<String>,
        recipient: impl Into<String>,
        ticket_id: Option<String>,
        task_description: impl Into<String>,
        context: Value,
    ) -> Self {
        Self {
            message_id: uuid::Uuid::new_v4().to_string(),
            sender_agent_id: sender.into(),
            recipient_agent_id: recipient.into(),
            ticket_id,
            message_type: A2aMessageType::DelegationRequest,
            payload: serde_json::json!({
                "description": task_description.into(),
                "context": context
            }),
            timestamp: Utc::now(),
        }
    }

    pub fn new_response(
        sender: impl Into<String>,
        recipient: impl Into<String>,
        ticket_id: Option<String>,
        result: Value,
    ) -> Self {
        Self {
            message_id: uuid::Uuid::new_v4().to_string(),
            sender_agent_id: sender.into(),
            recipient_agent_id: recipient.into(),
            ticket_id,
            message_type: A2aMessageType::DelegationResponse,
            payload: result,
            timestamp: Utc::now(),
        }
    }
}
