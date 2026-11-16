use super::manager::{SubAgentManager, SubAgentState};
use crate::tools::error::{Result, ToolError};
use crate::tools::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

struct WaitGuard<'a> {
    manager: &'a SubAgentManager,
    agent_id: String,
    registered: bool,
}

impl<'a> WaitGuard<'a> {
    fn enter(manager: &'a SubAgentManager, agent_id: &str) -> Self {
        Self {
            manager,
            agent_id: agent_id.to_string(),
            registered: manager.enter_wait(agent_id),
        }
    }
}

impl Drop for WaitGuard<'_> {
    fn drop(&mut self) {
        if self.registered {
            self.manager.leave_wait(&self.agent_id);
        }
    }
}

pub struct WaitAgentTool {
    manager: Arc<SubAgentManager>,
}

impl WaitAgentTool {
    pub fn new(manager: Arc<SubAgentManager>) -> Self {
        Self { manager }
    }
}

#[async_trait]
impl Tool for WaitAgentTool {
    fn name(&self) -> &str {
        "wait_agent"
    }

    fn description(&self) -> &str {
        "Wait for a spawned sub-agent to complete and return its output. \
         If the agent is already finished, returns immediately. \
         Use with an optional timeout_secs (default: 300s)."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "agent_id": {
                    "type": "string",
                    "description": "The ID returned by spawn_agent"
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": "Maximum seconds to wait (default: 300)",
                    "default": 300
                }
            },
            "required": ["agent_id"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![]
    }

    fn requires_approval(&self) -> bool {
        false
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let raw_agent_id = input
            .get("agent_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ToolError::InvalidInput("'agent_id' is required".into()))?;

        let timeout_secs = input
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(300);

        let agent_id = match self.resolve_agent_id(raw_agent_id, context.session_id) {
            Some(id) => id,
            None => {
                return Ok(ToolResult::error(
                    self.unknown_agent_message(raw_agent_id, context.session_id),
                ));
            }
        };
        let agent_id = agent_id.as_str();

        let _wait_guard = WaitGuard::enter(&self.manager, agent_id);

        if let Some(result) = self.terminal_or_pause_result(agent_id) {
            return Ok(result);
        }

        let deadline =
            tokio::time::Instant::now() + std::time::Duration::from_secs(timeout_secs.max(1));
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(250));
        ticker.tick().await;
        loop {
            if let Some(result) = self.terminal_or_pause_result(agent_id) {
                return Ok(result);
            }
            if tokio::time::Instant::now() >= deadline {
                let partial = self.manager.get_output(agent_id).unwrap_or_default();
                let progress_hint = if partial.is_empty() {
                    "No output yet.".to_string()
                } else {
                    let preview = if partial.len() > 1200 {
                        let mut end = 1200;
                        while !partial.is_char_boundary(end) {
                            end -= 1;
                        }
                        format!("{}…", &partial[..end])
                    } else {
                        partial.clone()
                    };
                    format!("Latest progress from sub-agent so far:\n{}", preview)
                };
                return Ok(ToolResult::success(format!(
                    "Sub-agent {} still running after {}s. Call wait_agent again \
                     with a longer timeout_secs to keep polling, or close_agent \
                     to cancel.\n\n{}",
                    agent_id, timeout_secs, progress_hint
                )));
            }
            ticker.tick().await;
        }
    }
}

impl WaitAgentTool {
    pub(crate) fn resolve_agent_id(&self, raw: &str, parent_session_id: Uuid) -> Option<String> {
        let active = self.manager.list_for_parent(parent_session_id);

        if active.iter().any(|(id, _, _)| id == raw) {
            return Some(raw.to_string());
        }

        if raw.len() >= 4 {
            let prefix_hits: Vec<&(String, String, _)> = active
                .iter()
                .filter(|(id, _, _)| id.starts_with(raw))
                .collect();
            if prefix_hits.len() == 1 {
                return Some(prefix_hits[0].0.clone());
            }
        }

        let label_hits: Vec<&(String, String, _)> = active
            .iter()
            .filter(|(_, label, _)| label.eq_ignore_ascii_case(raw))
            .collect();
        if label_hits.len() == 1 {
            return Some(label_hits[0].0.clone());
        }

        None
    }

    pub(crate) fn unknown_agent_message(&self, raw: &str, parent_session_id: Uuid) -> String {
        let active = self.manager.list_for_parent(parent_session_id);
        if active.is_empty() {
            return format!(
                "No sub-agent found with id or label '{}'. \
                 You have no active sub-agents — spawn one first with spawn_agent.",
                raw
            );
        }
        let mut listing = String::new();
        for (id, label, state) in &active {
            listing.push_str(&format!(
                "  - {} (label: {}, state: {:?})\n",
                id, label, state
            ));
        }
        format!(
            "No sub-agent matched '{}'. {} agent{} active:\n{}\n\
             Call wait_agent with the full id from the list above, or the agent's label.",
            raw,
            active.len(),
            if active.len() == 1 { "" } else { "s" },
            listing.trim_end()
        )
    }

    fn terminal_or_pause_result(&self, agent_id: &str) -> Option<ToolResult> {
        let state = self.manager.get_state(agent_id)?;
        match state {
            SubAgentState::Completed => {
                let output = self.manager.get_output(agent_id).unwrap_or_default();
                Some(ToolResult::success(format!(
                    "Sub-agent {} completed.\n\nOutput:\n{}",
                    agent_id, output
                )))
            }
            SubAgentState::AwaitingInput => {
                let output = self.manager.get_output(agent_id).unwrap_or_default();
                Some(ToolResult::success(format!(
                    "Sub-agent {} finished a round and is paused for input.\n\n\
                     Round output:\n{}\n\n\
                     Call send_input to continue, or close_agent if done.",
                    agent_id, output
                )))
            }
            SubAgentState::Failed(err) => Some(ToolResult::error(format!(
                "Sub-agent {} failed: {}",
                agent_id, err
            ))),
            SubAgentState::Cancelled => Some(ToolResult::error(format!(
                "Sub-agent {} was cancelled",
                agent_id
            ))),
            SubAgentState::Running => None,
        }
    }
}
