//! Recovered backend-neutral contracts; cczzzz

use crate::AgentMessageRow;
use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::Value;
use std::sync::Arc;

#[async_trait]
pub trait AgentMessageRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AgentMessageRepository>;
    async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&Value>,
        correlation_id: Option<&str>,
    ) -> Result<AgentMessageRow>;
    async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>>;
    async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>>;
    async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> Result<AgentMessageRow>;
    async fn ack_agent_message(&self, message_id: &str, bot_id: &str) -> Result<AgentMessageRow>;
    /// Write a message with an explicit address.
    ///
    /// A direct message has a recipient, a room message has a group, and a
    /// swarm message has a swarm. The agent inbox methods above validate that
    /// the named bots exist; a conversation may be carried by a person or a
    /// room member the bot directory does not know, so the conversation
    /// surface appends through this method instead.
    async fn insert_owner_message(&self, message: &AgentMessageRow) -> Result<AgentMessageRow>;
    /// The owner's messages for one conversation, oldest first.
    async fn list_owner_messages(
        &self,
        group_id: Option<&str>,
        participant: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>>;
    async fn get_owner_message(&self, message_id: &str) -> Result<Option<AgentMessageRow>>;
    /// Replace the mutable parts of a message: its text, payload and pin.
    async fn replace_owner_message(&self, message: &AgentMessageRow) -> Result<bool>;
    async fn delete_owner_message(&self, message_id: &str) -> Result<bool>;
}
