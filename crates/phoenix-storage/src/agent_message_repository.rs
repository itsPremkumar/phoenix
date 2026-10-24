//! Backend-neutral storage for the workforce agent message plane.

use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::Value;

use crate::{AgentMessageRow, Store};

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

#[async_trait]
impl AgentMessageRepository for Store {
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
    ) -> Result<AgentMessageRow> {
        Store::send_agent_message(
            self,
            swarm_id,
            topic,
            from_bot,
            to_bot,
            kind,
            content,
            payload,
            correlation_id,
        )
        .await
    }
    async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        Store::list_agent_messages(self, swarm_id, to_bot, limit).await
    }
    async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>> {
        Store::bot_inbox(self, bot_id, unread_only, limit).await
    }
    async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> Result<AgentMessageRow> {
        Store::mark_agent_message_read(self, message_id, bot_id).await
    }
    async fn ack_agent_message(&self, message_id: &str, bot_id: &str) -> Result<AgentMessageRow> {
        Store::ack_agent_message(self, message_id, bot_id).await
    }
}
