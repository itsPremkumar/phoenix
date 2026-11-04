//! `AgentRegistry` (`swarms/structs/agent_registry.py` port): a thread-safe
//! name→agent registry with duplicate protection and queries.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::error::{Result, SwarmsError};
use parking_lot::RwLock;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Thread-safe agent registry.
#[derive(Debug, Clone, Default)]
pub struct AgentRegistry {
    name: String,
    agents: Arc<RwLock<BTreeMap<String, Arc<SwarmAgent>>>>,
}

impl AgentRegistry {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            agents: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }

    pub fn registry_name(&self) -> &str {
        &self.name
    }

    /// Register an agent; duplicate names are rejected (`add`).
    pub fn add(&self, agent: Arc<SwarmAgent>) -> Result<()> {
        let mut agents = self.agents.write();
        if agents.contains_key(&agent.name) {
            return Err(SwarmsError::invalid(format!(
                "agent '{}' already registered",
                agent.name
            )));
        }
        agents.insert(agent.name.clone(), agent);
        Ok(())
    }

    /// Register many agents at once.
    pub fn add_many(&self, agents: Vec<Arc<SwarmAgent>>) -> Result<()> {
        for agent in agents {
            self.add(agent)?;
        }
        Ok(())
    }

    pub fn delete(&self, name: &str) -> bool {
        self.agents.write().remove(name).is_some()
    }

    pub fn get(&self, name: &str) -> Option<Arc<SwarmAgent>> {
        self.agents.read().get(name).cloned()
    }

    /// Replace an existing agent (`update_agent`).
    pub fn update_agent(&self, agent: Arc<SwarmAgent>) -> Result<()> {
        let mut agents = self.agents.write();
        if !agents.contains_key(&agent.name) {
            return Err(SwarmsError::NotFound(format!("agent '{}'", agent.name)));
        }
        agents.insert(agent.name.clone(), agent);
        Ok(())
    }

    pub fn list_agents(&self) -> Vec<String> {
        self.agents.read().keys().cloned().collect()
    }

    pub fn return_all_agents(&self) -> Vec<Arc<SwarmAgent>> {
        self.agents.read().values().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.agents.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Filter agents by a predicate over their config (`query`).
    pub fn query(
        &self,
        condition: impl Fn(&SwarmAgent) -> bool,
    ) -> Vec<Arc<SwarmAgent>> {
        self.agents
            .read()
            .values()
            .filter(|a| condition(a))
            .cloned()
            .collect()
    }

    /// Registry snapshot as JSON (`agents_to_json`).
    pub fn to_json(&self) -> serde_json::Value {
        let agents: Vec<serde_json::Value> = self
            .agents
            .read()
            .values()
            .map(|a| a.to_config())
            .collect();
        serde_json::json!({
            "name": self.name,
            "count": agents.len(),
            "agents": agents,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::structures::SwarmStructure as _;
    use crate::swarms::llm::ScriptedLlm;

    #[test]
    fn registry_add_get_query() {
        let registry = AgentRegistry::new("team");
        let make = |name: &str, role: &str| {
            Arc::new(SwarmAgent::builder(name, Arc::new(ScriptedLlm::from_texts(vec!["x"])))
                .role(role)
                .build())
        };
        registry.add(make("alpha", "worker")).unwrap();
        registry.add(make("beta", "boss")).unwrap();
        assert!(registry.add(make("alpha", "worker")).is_err());
        assert_eq!(registry.list_agents(), vec!["alpha".to_owned(), "beta".to_owned()]);
        assert_eq!(registry.get("beta").unwrap().role, "boss");
        let bosses = registry.query(|a| a.role == "boss");
        assert_eq!(bosses.len(), 1);
        assert_eq!(registry.to_json()["count"], 2);
        assert!(registry.delete("alpha"));
        assert_eq!(registry.len(), 1);
        registry.update_agent(make("beta", "worker")).unwrap();
        assert_eq!(registry.get("beta").unwrap().role, "worker");
    }
}
