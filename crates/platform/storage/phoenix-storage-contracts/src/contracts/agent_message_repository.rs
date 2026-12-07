use crate::AgentMessageRow;
use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::Value;
use std::sync::Arc;

/// A message posted to a swarm blackboard or sent directly to a bot.
#[derive(Debug, Clone)]
pub struct AgentMessageDraft<'a> {
    pub swarm_id: Option<&'a str>,
    pub topic: Option<&'a str>,
    pub from_bot: &'a str,
    pub to_bot: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub content: &'a str,
    pub payload: Option<&'a Value>,
    pub correlation_id: Option<&'a str>,
}

#[async_trait]
pub trait AgentMessageRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AgentMessageRepository>;
    async fn send_agent_message(&self, draft: AgentMessageDraft<'_>) -> Result<AgentMessageRow>;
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
    async fn insert_owner_message(&self, message: &AgentMessageRow) -> Result<AgentMessageRow>;
    async fn list_owner_messages(
        &self,
        group_id: Option<&str>,
        participant: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentMessageRow>>;
    async fn get_owner_message(&self, message_id: &str) -> Result<Option<AgentMessageRow>>;
    async fn replace_owner_message(&self, message: &AgentMessageRow) -> Result<bool>;
    async fn delete_owner_message(&self, message_id: &str) -> Result<bool>;
}
