//! Router Orchestration Tools for Phoenix Superagent.

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde_json::Value;
use std::sync::Arc;

use crate::engine::SuperagentCoordinator;

pub struct SuperagentRouteTool {
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentRouteTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self { coordinator }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentRouteTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_route",
            "Routes explicit or inferred triggers into authorized tickets, attach to existing tickets, or ignore.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["accept", "attach", "ignore", "stop"]
                    },
                    "trigger_id": { "type": "string" },
                    "ticket_id": { "type": "string" },
                    "thread_id": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["action", "trigger_id"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["orchestration".into(), "routing".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("ignore");
        let trigger_id = arguments["trigger_id"].as_str().unwrap_or_default();
        let thread_id = arguments["thread_id"].as_str().unwrap_or("general");
        let reason = arguments["reason"].as_str().unwrap_or("No reason provided");

        match action {
            "accept" => {
                let slug = format!("task-{}", &trigger_id[..6.min(trigger_id.len())]);
                let mandate = crate::domain::policy::Mandate {
                    policy_version: "1.0.0".into(),
                    strength: crate::domain::policy::AdmissionStrength::Explicit,
                    authorized_scope: "explicit_route".into(),
                    matched_rule_ids: Vec::new(),
                    requester_id: "router".into(),
                    source_id: "router".into(),
                };

                match self
                    .coordinator
                    .accept_work(
                        trigger_id,
                        &slug,
                        "Task routed by orchestrator",
                        mandate,
                        thread_id,
                    )
                    .await
                {
                    Ok(ticket_id) => ToolOutput::ok(format!(
                        "Successfully created ticket {ticket_id} for trigger {trigger_id}"
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to accept work: {err}")),
                }
            }
            "stop" => {
                if let Some(ticket_id) = arguments["ticket_id"].as_str() {
                    match self.coordinator.repo().end_ticket(ticket_id, reason).await {
                        Ok(_) => {
                            ToolOutput::ok(format!("Ticket {ticket_id} ended by stop command"))
                        }
                        Err(err) => ToolOutput::error(format!("Failed to end ticket: {err}")),
                    }
                } else {
                    ToolOutput::error("ticket_id required for stop action")
                }
            }
            "ignore" => ToolOutput::ok(format!(
                "Trigger {trigger_id} ignored with reason: {reason}"
            )),
            _ => ToolOutput::error(format!("Unsupported routing action: {action}")),
        }
    }
}
