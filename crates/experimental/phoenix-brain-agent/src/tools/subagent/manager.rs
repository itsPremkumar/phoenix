use std::collections::HashMap;
use std::sync::RwLock;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub enum SubAgentState {
    Running,
    AwaitingInput,
    Completed,
    Failed(String),
    Cancelled,
}

pub struct SubAgent {
    pub id: String,

    pub label: String,

    pub session_id: Uuid,

    pub parent_session_id: Uuid,

    pub read_only: bool,

    pub include_brain: bool,

    pub allow_nested: bool,

    pub state: SubAgentState,

    pub cancel_token: CancellationToken,

    pub join_handle: Option<JoinHandle<()>>,

    pub input_tx: Option<mpsc::UnboundedSender<String>>,

    pub output: Option<String>,

    pub spawned_at: chrono::DateTime<chrono::Utc>,

    pub waiters: usize,
}

impl SubAgent {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        session_id: Uuid,
        parent_session_id: Uuid,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            session_id,
            parent_session_id,
            read_only: false,
            include_brain: false,
            allow_nested: true,
            state: SubAgentState::Running,
            cancel_token: CancellationToken::new(),
            join_handle: None,
            input_tx: None,
            output: None,
            spawned_at: chrono::Utc::now(),
            waiters: 0,
        }
    }
}

pub struct SubAgentManager {
    agents: RwLock<HashMap<String, SubAgent>>,
}

impl SubAgentManager {
    pub fn new() -> Self {
        Self {
            agents: RwLock::new(HashMap::new()),
        }
    }

    pub fn generate_id() -> String {
        Uuid::new_v4().to_string()[..8].to_string()
    }

    pub fn insert(&self, agent: SubAgent) {
        let id = agent.id.clone();
        self.agents
            .write()
            .expect("subagent manager lock poisoned")
            .insert(id, agent);
    }

    pub fn get_state(&self, id: &str) -> Option<SubAgentState> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.state.clone())
    }

    pub fn get_read_only(&self, id: &str) -> Option<bool> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.read_only)
    }

    pub fn get_include_brain(&self, id: &str) -> Option<bool> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.include_brain)
    }

    pub fn nesting_allowed_for_session(&self, session_id: Uuid) -> bool {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .values()
            .find(|a| a.session_id == session_id)
            .map(|a| a.allow_nested)
            .unwrap_or(true)
    }

    pub fn get_output(&self, id: &str) -> Option<String> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .and_then(|a| a.output.clone())
    }

    pub fn get_input_tx(&self, id: &str) -> Option<mpsc::UnboundedSender<String>> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .and_then(|a| a.input_tx.clone())
    }

    pub fn cancel(&self, id: &str) -> bool {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id)
            && matches!(
                agent.state,
                SubAgentState::Running | SubAgentState::AwaitingInput
            )
        {
            agent.cancel_token.cancel();
            agent.state = SubAgentState::Cancelled;
            agent.input_tx = None;
            return true;
        }
        false
    }

    pub fn take_join_handle(&self, id: &str) -> Option<JoinHandle<()>> {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        agents.get_mut(id).and_then(|a| a.join_handle.take())
    }

    pub fn update_output(&self, id: &str, output: String) {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id) {
            agent.output = Some(output);
        }
    }

    pub fn mark_awaiting_input(&self, id: &str) {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id)
            && agent.state == SubAgentState::Running
        {
            agent.state = SubAgentState::AwaitingInput;
        }
    }

    pub fn mark_running_again(&self, id: &str) {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id)
            && agent.state == SubAgentState::AwaitingInput
        {
            agent.state = SubAgentState::Running;
        }
    }

    pub fn enter_wait(&self, id: &str) -> bool {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        match agents.get_mut(id) {
            Some(agent) => {
                agent.waiters += 1;
                true
            }
            None => false,
        }
    }

    pub fn leave_wait(&self, id: &str) {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id) {
            agent.waiters = agent.waiters.saturating_sub(1);
        }
    }

    pub fn mark_completed(&self, id: &str, output: String) -> bool {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        match agents.get_mut(id) {
            Some(agent) => {
                agent.state = SubAgentState::Completed;
                agent.output = Some(output);
                agent.input_tx = None;
                agent.waiters == 0
            }
            None => false,
        }
    }

    pub fn complete_and_deliver(
        &self,
        id: &str,
        output: String,
        parent_session_id: uuid::Uuid,
        label: &str,
    ) -> bool {
        let should_push = self.mark_completed(id, output.clone());
        if should_push {
            crate::tools::subagent::spawn::push_result(
                parent_session_id,
                label,
                id,
                Ok(&output),
            );
        }
        should_push
    }

    pub fn mark_failed(&self, id: &str, error: String) -> bool {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        match agents.get_mut(id) {
            Some(agent) => {
                agent.state = SubAgentState::Failed(error);
                agent.input_tx = None;
                agent.waiters == 0
            }
            None => false,
        }
    }

    pub fn prepare_resume(
        &self,
        id: &str,
        cancel_token: CancellationToken,
        input_tx: mpsc::UnboundedSender<String>,
    ) -> bool {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id)
            && matches!(
                agent.state,
                SubAgentState::Completed | SubAgentState::Failed(_)
            )
        {
            agent.state = SubAgentState::Running;
            agent.cancel_token = cancel_token;
            agent.input_tx = Some(input_tx);
            agent.output = None;
            return true;
        }
        false
    }

    pub fn set_join_handle(&self, id: &str, handle: JoinHandle<()>) {
        let mut agents = self.agents.write().expect("subagent manager lock poisoned");
        if let Some(agent) = agents.get_mut(id) {
            agent.join_handle = Some(handle);
        }
    }

    pub fn list(&self) -> Vec<(String, String, SubAgentState)> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .values()
            .map(|a| (a.id.clone(), a.label.clone(), a.state.clone()))
            .collect()
    }

    pub fn list_for_parent(&self, parent_session_id: Uuid) -> Vec<(String, String, SubAgentState)> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .values()
            .filter(|a| a.parent_session_id == parent_session_id)
            .map(|a| (a.id.clone(), a.label.clone(), a.state.clone()))
            .collect()
    }

    pub fn alive_counts_for(&self, parent_session_id: Uuid) -> (usize, usize) {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .values()
            .filter(|a| a.parent_session_id == parent_session_id)
            .fold((0, 0), |(working, awaiting), a| match a.state {
                SubAgentState::Running => (working + 1, awaiting),
                SubAgentState::AwaitingInput => (working, awaiting + 1),
                _ => (working, awaiting),
            })
    }

    pub fn exists(&self, id: &str) -> bool {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .contains_key(id)
    }

    pub fn get_session_id(&self, id: &str) -> Option<Uuid> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.session_id)
    }

    pub fn get_label(&self, id: &str) -> Option<String> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.label.clone())
    }

    pub fn get_parent_session_id(&self, id: &str) -> Option<Uuid> {
        self.agents
            .read()
            .expect("subagent manager lock poisoned")
            .get(id)
            .map(|a| a.parent_session_id)
    }

    pub fn remove(&self, id: &str) -> Option<SubAgent> {
        self.agents
            .write()
            .expect("subagent manager lock poisoned")
            .remove(id)
    }

    pub fn format_running_for_compaction(&self) -> Option<String> {
        let active: Vec<(String, String, SubAgentState, Uuid)> = {
            let agents = self.agents.read().expect("subagent manager lock poisoned");
            agents
                .values()
                .filter(|a| {
                    matches!(
                        a.state,
                        SubAgentState::Running | SubAgentState::AwaitingInput
                    )
                })
                .map(|a| (a.id.clone(), a.label.clone(), a.state.clone(), a.session_id))
                .collect()
        };
        if active.is_empty() {
            return None;
        }
        let mut block = String::from(
            "## Running Sub-Agents\n\n\
             The following sub-agents were alive when compaction fired. \
             They are still running in the background. Use the IDs below with \
             `wait_agent`, `send_input`, `resume_agent`, or `close_agent`. \
             Do NOT spawn duplicates.\n\n\
             | Agent ID | Label | State | Session ID |\n\
             |----------|-------|-------|------------|\n",
        );
        for (id, label, state, session_id) in &active {
            let state_str = match state {
                SubAgentState::Running => "Running",
                SubAgentState::AwaitingInput => "AwaitingInput",
                _ => continue,
            };
            block.push_str(&format!(
                "| `{id}` | {label} | {state_str} | `{session_id}` |\n",
            ));
        }
        Some(block)
    }
}

impl Default for SubAgentManager {
    fn default() -> Self {
        Self::new()
    }
}
