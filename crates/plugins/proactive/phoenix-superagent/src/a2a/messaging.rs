//! Agent-to-Agent (A2A) Chat, Collaboration, and Delegation Protocol.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};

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

    pub fn new_consultation(
        sender: impl Into<String>,
        recipient: impl Into<String>,
        ticket_id: Option<String>,
        query: impl Into<String>,
    ) -> Self {
        Self {
            message_id: uuid::Uuid::new_v4().to_string(),
            sender_agent_id: sender.into(),
            recipient_agent_id: recipient.into(),
            ticket_id,
            message_type: A2aMessageType::PeerConsultation,
            payload: serde_json::json!({ "query": query.into() }),
            timestamp: Utc::now(),
        }
    }
}

/// Agent-to-Agent Direct Communication Bus.
#[derive(Clone, Default)]
pub struct A2aMessageBus {
    subscribers: Arc<RwLock<HashMap<String, mpsc::UnboundedSender<A2aMessage>>>>,
    history: Arc<RwLock<Vec<A2aMessage>>>,
}

impl A2aMessageBus {
    pub fn new() -> Self {
        Self {
            subscribers: Arc::new(RwLock::new(HashMap::new())),
            history: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Subscribes an agent to receive direct A2A messages.
    pub async fn register_agent(&self, agent_id: &str) -> mpsc::UnboundedReceiver<A2aMessage> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut subs = self.subscribers.write().await;
        subs.insert(agent_id.to_string(), tx);
        rx
    }

    /// Unregisters an agent upon shutdown or task completion.
    pub async fn unregister_agent(&self, agent_id: &str) {
        let mut subs = self.subscribers.write().await;
        subs.remove(agent_id);
    }

    /// Dispatches a message to a specific agent's inbox.
    pub async fn send_direct(&self, message: A2aMessage) -> Result<(), String> {
        let subs = self.subscribers.read().await;
        if let Some(tx) = subs.get(&message.recipient_agent_id) {
            let mut hist = self.history.write().await;
            hist.push(message.clone());
            tx.send(message)
                .map_err(|e| format!("Failed to deliver A2A message: {e}"))?;
            Ok(())
        } else {
            Err(format!(
                "Recipient agent '{}' is not registered on A2A bus",
                message.recipient_agent_id
            ))
        }
    }

    /// Returns recorded message history for a specific ticket.
    pub async fn get_ticket_history(&self, ticket_id: &str) -> Vec<A2aMessage> {
        let hist = self.history.read().await;
        hist.iter()
            .filter(|m| m.ticket_id.as_deref() == Some(ticket_id))
            .cloned()
            .collect()
    }
}
