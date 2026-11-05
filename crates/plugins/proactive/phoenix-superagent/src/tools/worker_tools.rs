//! Worker Session Tools for Phoenix Superagent.

use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde_json::Value;
use std::sync::Arc;

use crate::domain::stage::ReportStatus;
use crate::engine::SuperagentCoordinator;

/// Worker tool to report progress and completion.
pub struct SuperagentWorkerReportTool {
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentWorkerReportTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self { coordinator }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerReportTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_report",
            "Reports execution status from worker session (ready, waiting, blocked, failed, dropped).",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "status": {
                        "type": "string",
                        "enum": ["ready", "waiting", "blocked", "failed", "dropped"]
                    },
                    "summary": { "type": "string" },
                    "pull_request_url": { "type": "string" },
                    "details": { "type": "string" }
                },
                "required": ["ticket_id", "assignment_id", "status", "summary"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["worker".into(), "reporting".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let ticket_id = arguments["ticket_id"].as_str().unwrap_or_default();
        let assignment_id = arguments["assignment_id"].as_str().unwrap_or_default();
        let status_str = arguments["status"].as_str().unwrap_or("waiting");
        let summary = arguments["summary"].as_str().unwrap_or_default();
        let pr_url = arguments["pull_request_url"]
            .as_str()
            .map(ToString::to_string);
        let details = arguments["details"].as_str().map(ToString::to_string);

        let status = match status_str {
            "ready" => ReportStatus::Ready,
            "blocked" => ReportStatus::Blocked,
            "failed" => ReportStatus::Failed,
            "dropped" => ReportStatus::Dropped,
            _ => ReportStatus::Waiting,
        };

        let report = crate::domain::model::AssignmentReport {
            status,
            summary: summary.to_string(),
            pull_request_url: pr_url,
            details,
            reported_at: Utc::now(),
        };

        match self
            .coordinator
            .handle_worker_report(ticket_id, assignment_id, report)
            .await
        {
            Ok(_) => ToolOutput::ok(format!(
                "Report accepted. Ticket stage updated to {:?}",
                status
            )),
            Err(err) => ToolOutput::error(format!("Failed to record worker report: {err}")),
        }
    }
}

/// Worker tool to ask a single structured question to a human.
pub struct SuperagentWorkerAttentionTool {
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentWorkerAttentionTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self { coordinator }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerAttentionTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_attention",
            "Poses a single structured question with options to a human, pausing the ticket until answered.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" },
                    "prompt": { "type": "string" },
                    "options": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                },
                "required": ["ticket_id", "prompt", "options"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["worker".into(), "attention".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let ticket_id = arguments["ticket_id"].as_str().unwrap_or_default();
        let prompt = arguments["prompt"].as_str().unwrap_or_default();
        let options: Vec<String> = arguments["options"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();

        match self
            .coordinator
            .ask_human_attention(ticket_id, prompt, options)
            .await
        {
            Ok(_) => ToolOutput::ok(
                "Attention question posed successfully. Ticket moved to AwaitingAnswer.",
            ),
            Err(err) => ToolOutput::error(format!("Failed to pose attention question: {err}")),
        }
    }
}

/// Worker tool to subscribe to a related thread for context.
pub struct SuperagentWorkerFollowTool {
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentWorkerFollowTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self { coordinator }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerFollowTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_follow",
            "Subscribes the ticket to an additional thread (e.g. related Issue or PR) for context fan-out.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" },
                    "thread_id": { "type": "string" }
                },
                "required": ["ticket_id", "thread_id"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 2048;
        spec.categories = vec!["worker".into(), "subscriptions".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let ticket_id = arguments["ticket_id"].as_str().unwrap_or_default();
        let thread_id = arguments["thread_id"].as_str().unwrap_or_default();

        match self
            .coordinator
            .repo()
            .add_subscription(ticket_id, thread_id, true)
            .await
        {
            Ok(_) => ToolOutput::ok(format!(
                "Successfully followed thread {thread_id} for context"
            )),
            Err(err) => ToolOutput::error(format!("Failed to follow thread: {err}")),
        }
    }
}
