//! Recovered backend-neutral contracts; no database implementation.

use crate::AgentMessageRow;
use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::Value;

#[async_trait]
pub trait AgentMessageRepository: Send + Sync {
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
}
