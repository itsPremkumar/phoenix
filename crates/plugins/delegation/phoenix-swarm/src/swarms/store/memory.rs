//! In-memory [`SwarmsStore`] — ephemeral backend for tests and short-lived runs.

use super::*;
use parking_lot::Mutex;
use std::collections::HashMap;

#[derive(Debug, Default)]
struct MemoryState {
    agents: HashMap<String, AgentRecord>,
    conversations: HashMap<String, ConversationRecord>,
    runs: HashMap<String, SwarmRunRecord>,
    events: Vec<RunEventRecord>,
    artifacts: Vec<ArtifactRecord>,
    memory: Vec<MemoryRecord>,
    event_seq: u64,
}

/// Thread-safe ephemeral store. Keyword memory scoring matches the SurrealDB
/// backend so tests exercise the same retrieval semantics.
#[derive(Debug, Default)]
pub struct MemorySwarmsStore {
    state: Mutex<MemoryState>,
}

impl MemorySwarmsStore {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Tokenized keyword-overlap score in [0, 1] shared by both backends.
pub(crate) fn keyword_score(text: &str, query: &str) -> f64 {
    let lowered_text = text.to_lowercase();
    let lowered_query = query.to_lowercase();
    let terms: Vec<&str> = lowered_query
        .split(|c: char| c.is_whitespace() || c == ',' || c == '_' || c == '.')
        .filter(|t| t.len() > 1)
        .collect();
    if terms.is_empty() {
        return 0.0;
    }
    let hits = terms.iter().filter(|t| lowered_text.contains(**t)).count() as f64;
    hits / terms.len() as f64
}

#[async_trait]
impl SwarmsStore for MemorySwarmsStore {
    async fn migrate(&self) -> Result<()> {
        Ok(())
    }

    async fn put_agent(&self, agent: &AgentRecord) -> Result<()> {
        self.state
            .lock()
            .agents
            .insert(agent.agent_id.clone(), agent.clone());
        Ok(())
    }

    async fn get_agent(&self, agent_id: &str) -> Result<Option<AgentRecord>> {
        Ok(self.state.lock().agents.get(agent_id).cloned())
    }

    async fn find_agent_by_name(&self, name: &str) -> Result<Option<AgentRecord>> {
        Ok(self
            .state
            .lock()
            .agents
            .values()
            .find(|a| a.name == name)
            .cloned())
    }

    async fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        let mut all: Vec<AgentRecord> = self.state.lock().agents.values().cloned().collect();
        all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(all)
    }

    async fn delete_agent(&self, agent_id: &str) -> Result<()> {
        self.state.lock().agents.remove(agent_id);
        Ok(())
    }

    async fn put_conversation(&self, conversation: &ConversationRecord) -> Result<()> {
        self.state
            .lock()
            .conversations
            .insert(conversation.conversation_id.clone(), conversation.clone());
        Ok(())
    }

    async fn get_conversation(&self, conversation_id: &str) -> Result<Option<ConversationRecord>> {
        Ok(self
            .state
            .lock()
            .conversations
            .get(conversation_id)
            .cloned())
    }

    async fn list_conversations(&self, limit: usize) -> Result<Vec<ConversationRecord>> {
        let mut all: Vec<ConversationRecord> =
            self.state.lock().conversations.values().cloned().collect();
        all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        all.truncate(limit);
        Ok(all)
    }

    async fn delete_conversation(&self, conversation_id: &str) -> Result<()> {
        self.state.lock().conversations.remove(conversation_id);
        Ok(())
    }

    async fn put_run(&self, run: &SwarmRunRecord) -> Result<()> {
        self.state
            .lock()
            .runs
            .insert(run.run_id.clone(), run.clone());
        Ok(())
    }

    async fn update_run(
        &self,
        run_id: &str,
        state: RunState,
        output: Option<&str>,
        error: Option<&str>,
        usage: Option<Value>,
    ) -> Result<()> {
        let mut state_guard = self.state.lock();
        if let Some(run) = state_guard.runs.get_mut(run_id) {
            run.state = state;
            if let Some(o) = output {
                run.output = Some(o.to_owned());
            }
            if let Some(e) = error {
                run.error = Some(e.to_owned());
            }
            if let Some(u) = usage {
                run.usage = u;
            }
            run.updated_at = now_string();
            if matches!(
                state,
                RunState::Completed | RunState::Failed | RunState::Cancelled
            ) {
                run.finished_at = Some(now_string());
            }
        }
        Ok(())
    }

    async fn get_run(&self, run_id: &str) -> Result<Option<SwarmRunRecord>> {
        Ok(self.state.lock().runs.get(run_id).cloned())
    }

    async fn list_runs(
        &self,
        swarm_type: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRunRecord>> {
        let mut all: Vec<SwarmRunRecord> = self
            .state
            .lock()
            .runs
            .values()
            .filter(|r| swarm_type.is_none_or(|t| r.swarm_type == t))
            .cloned()
            .collect();
        all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        all.truncate(limit);
        Ok(all)
    }

    async fn append_run_event(&self, event: &RunEventRecord) -> Result<()> {
        let mut state = self.state.lock();
        state.event_seq += 1;
        let mut event = event.clone();
        event.seq = state.event_seq;
        state.events.push(event);
        Ok(())
    }

    async fn list_run_events(&self, run_id: &str, limit: usize) -> Result<Vec<RunEventRecord>> {
        let mut events: Vec<RunEventRecord> = self
            .state
            .lock()
            .events
            .iter()
            .filter(|e| e.run_id == run_id)
            .cloned()
            .collect();
        events.sort_by_key(|e| e.seq);
        events.truncate(limit);
        Ok(events)
    }

    async fn put_artifact(&self, artifact: &ArtifactRecord) -> Result<()> {
        self.state.lock().artifacts.push(artifact.clone());
        Ok(())
    }

    async fn list_artifacts(&self, run_id: &str) -> Result<Vec<ArtifactRecord>> {
        Ok(self
            .state
            .lock()
            .artifacts
            .iter()
            .filter(|a| a.run_id == Some(run_id.to_owned()))
            .cloned()
            .collect())
    }

    async fn put_memory(&self, memory: &MemoryRecord) -> Result<()> {
        self.state.lock().memory.push(memory.clone());
        Ok(())
    }

    async fn search_memory(
        &self,
        agent_name: Option<&str>,
        query: &str,
        k: usize,
    ) -> Result<Vec<MemoryRecord>> {
        let mut hits: Vec<MemoryRecord> = self
            .state
            .lock()
            .memory
            .iter()
            .filter(|m| agent_name.is_none_or(|a| m.agent_name == a))
            .filter_map(|m| {
                let score = keyword_score(&m.text, query);
                if score > 0.0 {
                    let mut hit = m.clone();
                    hit.score = score;
                    Some(hit)
                } else {
                    None
                }
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(k);
        Ok(hits)
    }

    async fn delete_memory(&self, memory_id: &str) -> Result<()> {
        self.state
            .lock()
            .memory
            .retain(|m| m.memory_id != memory_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trips_and_scores() {
        let store = MemorySwarmsStore::new();
        store.migrate().await.unwrap();
        store
            .put_memory(&MemoryRecord {
                memory_id: "m1".into(),
                agent_name: "alpha".into(),
                text: "the deployment pipeline uses surrealdb".into(),
                score: 0.0,
                metadata: None,
                created_at: now_string(),
            })
            .await
            .unwrap();
        let hits = store
            .search_memory(Some("alpha"), "surrealdb deployment", 3)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].score > 0.0);
    }
}
