pub mod memory;
#[cfg(feature = "surrealdb")]
pub mod surrealdb;

#[cfg(feature = "surrealdb")]
use ::surrealdb::types::SurrealValue;
use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::swarms::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
pub enum RunState {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl RunState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRecord {
    pub agent_id: String,
    pub name: String,
    pub description: String,
    pub role: String,
    pub system_prompt: Option<String>,
    pub model_name: String,
    pub max_loops: usize,
    pub output_type: String,
    pub tools: Vec<Value>,
    pub tags: Vec<String>,
    pub config: Value,
    pub created_at: String,
    pub updated_at: String,
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub conversation_id: String,
    pub name: String,
    pub swarm_type: Option<String>,
    pub run_id: Option<String>,
    pub messages: Vec<Value>,
    pub created_at: String,
    pub updated_at: String,
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmRunRecord {
    pub run_id: String,
    pub swarm_type: String,
    pub swarm_name: String,
    pub task: String,
    pub state: RunState,
    pub output: Option<String>,
    pub error: Option<String>,
    pub usage: Value,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunEventRecord {
    pub event_id: String,
    pub run_id: String,
    pub seq: u64,
    pub kind: String,
    pub actor: String,
    pub payload: Value,
    pub created_at: String,
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub artifact_id: String,
    pub run_id: Option<String>,
    pub agent_name: Option<String>,
    pub kind: String,
    pub path: Option<String>,
    pub content: Option<String>,
    pub created_at: String,
}

#[cfg_attr(feature = "surrealdb", derive(::surrealdb::types::SurrealValue))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub memory_id: String,
    pub agent_name: String,
    pub text: String,
    pub score: f64,
    pub metadata: Option<Value>,
    pub created_at: String,
}

#[async_trait]
pub trait SwarmsStore: Send + Sync + std::fmt::Debug {
    async fn migrate(&self) -> Result<()>;

    async fn put_agent(&self, agent: &AgentRecord) -> Result<()>;
    async fn get_agent(&self, agent_id: &str) -> Result<Option<AgentRecord>>;
    async fn find_agent_by_name(&self, name: &str) -> Result<Option<AgentRecord>>;
    async fn list_agents(&self) -> Result<Vec<AgentRecord>>;
    async fn delete_agent(&self, agent_id: &str) -> Result<()>;

    async fn put_conversation(&self, conversation: &ConversationRecord) -> Result<()>;
    async fn get_conversation(&self, conversation_id: &str) -> Result<Option<ConversationRecord>>;
    async fn list_conversations(&self, limit: usize) -> Result<Vec<ConversationRecord>>;
    async fn delete_conversation(&self, conversation_id: &str) -> Result<()>;

    async fn put_run(&self, run: &SwarmRunRecord) -> Result<()>;
    async fn update_run(
        &self,
        run_id: &str,
        state: RunState,
        output: Option<&str>,
        error: Option<&str>,
        usage: Option<Value>,
    ) -> Result<()>;
    async fn get_run(&self, run_id: &str) -> Result<Option<SwarmRunRecord>>;
    async fn list_runs(
        &self,
        swarm_type: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRunRecord>>;

    async fn append_run_event(&self, event: &RunEventRecord) -> Result<()>;
    async fn list_run_events(&self, run_id: &str, limit: usize) -> Result<Vec<RunEventRecord>>;

    async fn put_artifact(&self, artifact: &ArtifactRecord) -> Result<()>;
    async fn list_artifacts(&self, run_id: &str) -> Result<Vec<ArtifactRecord>>;

    async fn put_memory(&self, memory: &MemoryRecord) -> Result<()>;
    async fn search_memory(
        &self,
        agent_name: Option<&str>,
        query: &str,
        k: usize,
    ) -> Result<Vec<MemoryRecord>>;
    async fn delete_memory(&self, memory_id: &str) -> Result<()>;
}

pub fn now_string() -> String {
    Utc::now().to_rfc3339()
}

pub use memory::MemorySwarmsStore;
#[cfg(feature = "surrealdb")]
pub use surrealdb::SurrealSwarmsStore;
