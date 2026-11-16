use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{PhoenixError, RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

use super::enforce::{CapabilityGuard, CapabilityViolation};
use super::router_tools::{
    null_as_default, parse_args, refuse_ended, resolve_unique_open_ticket_for_trigger,
    validate_char_budget, validate_word_budget,
};
use crate::domain::model::{AssignmentReport, Ticket};
use crate::domain::stage::{ReportStatus, TicketStage};
use crate::engine::SuperagentCoordinator;
use crate::storage::SuperagentRepository;

pub const ACK_MAX_WORDS: usize = 100;
pub const HANDBACK_MAX_CHARS: usize = 300;
pub const UNRELATED_MAX_CHARS: usize = 300;

pub struct SuperagentWorkerReportTool {
    coordinator: Arc<SuperagentCoordinator>,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerReportTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            coordinator,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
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

        if let Err(violation) = enforce_report_payload(
            self.capabilities.as_ref(),
            &report.summary,
            report.pull_request_url.as_deref(),
            report.details.as_deref(),
        ) {
            return ToolOutput::error(PhoenixError::from(violation).to_string());
        }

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

pub struct SuperagentWorkerAttentionTool {
    coordinator: Arc<SuperagentCoordinator>,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerAttentionTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            coordinator,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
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

pub struct SuperagentWorkerFollowTool {
    coordinator: Arc<SuperagentCoordinator>,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerFollowTool {
    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            coordinator,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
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

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerAckArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerHandbackArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerUnrelatedArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub thread: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
}

pub(crate) fn enforce_report_payload(
    guard: Option<&CapabilityGuard>,
    summary: &str,
    pull_request_url: Option<&str>,
    details: Option<&str>,
) -> Result<(), CapabilityViolation> {
    let _ = (guard, summary, pull_request_url, details);
    Ok(())
}

pub(crate) fn plan_unrelated(
    subscribed: Vec<Option<Ticket>>,
) -> Result<(Vec<String>, usize), String> {
    if subscribed.is_empty() {
        return Err("no tickets are subscribed to the thread; nothing to mark unrelated".into());
    }
    let mut open = Vec::new();
    let mut ended = 0usize;
    for ticket in subscribed.into_iter().flatten() {
        if ticket.ended_at.is_none() {
            open.push(ticket.id);
        } else {
            ended += 1;
        }
    }
    if open.is_empty() {
        return Err(format!(
            "all {ended} ticket(s) subscribed to the thread are ended; the stage rules refuse the operation"
        ));
    }
    Ok((open, ended))
}

pub struct SuperagentWorkerAckTool {
    repo: SuperagentRepository,
    coordinator: Arc<SuperagentCoordinator>,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerAckTool {
    pub fn new(repo: SuperagentRepository, coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            repo,
            coordinator,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerAckTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_ack",
            "Acknowledges taking the trigger's work in the worker session (100 words max). The ack is recorded as a working progress report on the ticket's live assignment.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["trigger_id", "text"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["worker".into(), "acknowledgement".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<WorkerAckArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.trigger_id.trim().is_empty() {
            return ToolOutput::error("trigger_id is required");
        }
        if args.text.trim().is_empty() {
            return ToolOutput::error("text is required");
        }
        if let Err(err) = validate_word_budget(&args.text, ACK_MAX_WORDS, "text") {
            return ToolOutput::error(err);
        }

        let ticket =
            match resolve_unique_open_ticket_for_trigger(&self.repo, &args.trigger_id).await {
                Ok(ticket) => ticket,
                Err(err) => return ToolOutput::error(err),
            };
        if let Err(err) = refuse_ended(&ticket) {
            return ToolOutput::error(err);
        }
        let assignment = match self.repo.get_active_assignment_for_ticket(&ticket.id).await {
            Ok(Some(assignment)) => assignment,
            Ok(None) => {
                return ToolOutput::error(format!(
                    "no active assignment on ticket {}; an ack applies to a live worker assignment",
                    ticket.id
                ))
            }
            Err(err) => return ToolOutput::error(err),
        };

        let report = AssignmentReport {
            status: ReportStatus::Working,
            summary: args.text,
            pull_request_url: None,
            details: None,
            reported_at: Utc::now(),
        };
        match self
            .coordinator
            .handle_worker_report(&ticket.id, &assignment.id, report)
            .await
        {
            Ok(()) => ToolOutput::ok(format!(
                "Ack recorded on ticket {} (assignment {}).",
                ticket.id, assignment.id
            )),
            Err(err) => ToolOutput::error(format!("Failed to record ack: {err}")),
        }
    }
}

pub struct SuperagentWorkerHandbackTool {
    repo: SuperagentRepository,
    coordinator: Arc<SuperagentCoordinator>,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerHandbackTool {
    pub fn new(repo: SuperagentRepository, coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            repo,
            coordinator,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerHandbackTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_handback",
            "Hands the trigger's work back to the router for re-delegation: the reason is recorded durably, the assignment is closed, and the ticket is re-queued for a fresh dispatch (reason max 300 characters).",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["trigger_id", "reason"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["worker".into(), "handback".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<WorkerHandbackArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.trigger_id.trim().is_empty() {
            return ToolOutput::error("trigger_id is required");
        }
        if args.reason.trim().is_empty() {
            return ToolOutput::error("reason is required");
        }
        if let Err(err) = validate_char_budget(&args.reason, HANDBACK_MAX_CHARS, "reason") {
            return ToolOutput::error(err);
        }

        let ticket =
            match resolve_unique_open_ticket_for_trigger(&self.repo, &args.trigger_id).await {
                Ok(ticket) => ticket,
                Err(err) => return ToolOutput::error(err),
            };
        if let Err(err) = refuse_ended(&ticket) {
            return ToolOutput::error(err);
        }
        let assignment = match self.repo.get_active_assignment_for_ticket(&ticket.id).await {
            Ok(Some(assignment)) => assignment,
            Ok(None) => {
                return ToolOutput::error(format!(
                    "no active assignment on ticket {}; a handback returns live worker work",
                    ticket.id
                ))
            }
            Err(err) => return ToolOutput::error(err),
        };

        let report = AssignmentReport {
            status: ReportStatus::Dropped,
            summary: format!("handback: {}", args.reason),
            pull_request_url: None,
            details: None,
            reported_at: Utc::now(),
        };
        if let Err(err) = self
            .coordinator
            .handle_worker_report(&ticket.id, &assignment.id, report.clone())
            .await
        {
            return ToolOutput::error(format!("Failed to record handback: {err}"));
        }
        if let Err(err) = self.repo.end_assignment(&assignment.id, Some(report)).await {
            return ToolOutput::error(format!("Failed to end the handed-back assignment: {err}"));
        }
        if let Err(err) = self
            .repo
            .update_ticket_stage(&ticket.id, TicketStage::Queued)
            .await
        {
            return ToolOutput::error(format!("Failed to re-queue the handed-back ticket: {err}"));
        }

        ToolOutput::ok(format!(
            "Ticket {} handed back and re-queued for re-dispatch (assignment {} closed).",
            ticket.id, assignment.id
        ))
    }
}

pub struct SuperagentWorkerUnrelatedTool {
    repo: SuperagentRepository,
    capabilities: Option<CapabilityGuard>,
}

impl SuperagentWorkerUnrelatedTool {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self {
            repo,
            capabilities: None,
        }
    }

    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    pub fn capabilities(&self) -> Option<&CapabilityGuard> {
        self.capabilities.as_ref()
    }
}

#[async_trait]
impl PhoenixTool for SuperagentWorkerUnrelatedTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_worker_unrelated",
            "Declares a thread unrelated to the work: the open tickets' subscriptions on it are demoted to context-only (no further work admissions from it). Refused when the thread's tickets are all ended.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "thread": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["thread", "reason"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["worker".into(), "subscriptions".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<WorkerUnrelatedArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.thread.trim().is_empty() {
            return ToolOutput::error("thread is required");
        }
        if args.reason.trim().is_empty() {
            return ToolOutput::error("reason is required");
        }
        if let Err(err) = validate_char_budget(&args.reason, UNRELATED_MAX_CHARS, "reason") {
            return ToolOutput::error(err);
        }

        let subscribed_ids = match self
            .repo
            .get_subscribed_tickets_for_thread(&args.thread)
            .await
        {
            Ok(ids) => ids,
            Err(err) => return ToolOutput::error(err),
        };
        let mut subscribed: Vec<Option<Ticket>> = Vec::with_capacity(subscribed_ids.len());
        for ticket_id in subscribed_ids {
            match self.repo.get_ticket(&ticket_id).await {
                Ok(ticket) => subscribed.push(ticket),
                Err(err) => return ToolOutput::error(err),
            }
        }
        let (open_ids, ended) = match plan_unrelated(subscribed) {
            Ok(plan) => plan,
            Err(err) => return ToolOutput::error(err),
        };
        for ticket_id in &open_ids {
            if let Err(err) = self
                .repo
                .add_subscription(ticket_id, &args.thread, true)
                .await
            {
                return ToolOutput::error(format!(
                    "Failed to demote the subscription of ticket {ticket_id}: {err}"
                ));
            }
        }

        ToolOutput::ok(format!(
            "Thread {:?} marked unrelated: {} ticket subscription(s) demoted to context-only, {} ended ticket(s) skipped. Reason carried in the tool-call audit trail.",
            args.thread,
            open_ids.len(),
            ended
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::TicketDomain;
    use crate::domain::policy::{AdmissionStrength, Mandate as DomainMandate};

    fn ticket_fixture(id: &str) -> Ticket {
        Ticket {
            id: id.into(),
            short_slug: format!("slug-{id}"),
            title: format!("Ticket {id}"),
            domain_kind: TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate: DomainMandate {
                policy_version: "test".into(),
                strength: AdmissionStrength::Explicit,
                authorized_scope: "test".into(),
                matched_rule_ids: Vec::new(),
                requester_id: "octocat".into(),
                source_id: "github".into(),
            },
            origin_trigger_id: "trigger-1".into(),
            work_directory: "/tmp/work".into(),
            channels: vec!["thread-1".into()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn ack_text_budget_is_enforced() {
        assert!(
            validate_word_budget(&"word ".repeat(ACK_MAX_WORDS), ACK_MAX_WORDS, "text").is_ok()
        );
        assert!(
            validate_word_budget(&"word ".repeat(ACK_MAX_WORDS + 1), ACK_MAX_WORDS, "text")
                .is_err()
        );
    }

    #[test]
    fn handback_reason_budget_is_enforced() {
        let reason = "x".repeat(HANDBACK_MAX_CHARS);
        assert!(validate_char_budget(&reason, HANDBACK_MAX_CHARS, "reason").is_ok());
        assert!(validate_char_budget(&format!("{reason}x"), HANDBACK_MAX_CHARS, "reason").is_err());
        assert!(validate_char_budget(
            &"é".repeat(UNRELATED_MAX_CHARS),
            UNRELATED_MAX_CHARS,
            "reason"
        )
        .is_ok());
    }

    #[test]
    fn ended_tickets_are_refused() {
        assert_eq!(refuse_ended(&ticket_fixture("t1")), Ok(()));
        let mut ended = ticket_fixture("t2");
        ended.ended_at = Some(Utc::now());
        ended.end_reason = Some("merged upstream".into());
        assert!(refuse_ended(&ended).is_err());
    }

    #[test]
    fn plan_unrelated_partitions_and_refuses() {
        assert!(plan_unrelated(Vec::new()).is_err());

        let mut ended = ticket_fixture("t-e");
        ended.ended_at = Some(Utc::now());
        assert!(plan_unrelated(vec![Some(ended.clone()), Some(ended)]).is_err());

        let mut ended = ticket_fixture("t-e");
        ended.ended_at = Some(Utc::now());
        let (open, ended_count) =
            plan_unrelated(vec![Some(ticket_fixture("t1")), None, Some(ended)])
                .expect("mixed plan");
        assert_eq!(open, vec!["t1".to_string()]);
        assert_eq!(ended_count, 1);
    }

    #[test]
    fn worker_arg_structs_default_and_tolerate_nulls() {
        let args: WorkerAckArgs = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(args.trigger_id.is_empty());
        assert!(args.text.is_empty());

        let args: WorkerHandbackArgs =
            serde_json::from_value(serde_json::json!({ "trigger_id": "t1", "reason": null }))
                .unwrap();
        assert_eq!(args.trigger_id, "t1");
        assert!(args.reason.is_empty());

        let args: WorkerUnrelatedArgs = serde_json::from_value(serde_json::json!({
            "thread": "thread-1", "reason": "not our scope"
        }))
        .unwrap();
        assert_eq!(args.thread, "thread-1");
        assert_eq!(args.reason, "not our scope");
    }

    use crate::mandate::{Capabilities, HostSpec, PathSpec};

    fn restrictive_guard() -> CapabilityGuard {
        CapabilityGuard::new(Capabilities {
            fs: vec![
                PathSpec {
                    glob: "src/**".into(),
                    write: true,
                },
                PathSpec {
                    glob: "docs/*.md".into(),
                    write: false,
                },
            ],
            net: vec![HostSpec {
                host: "api.github.com".into(),
                port: Some(443),
            }],
            shell_allow: vec!["cargo".into(), "git".into()],
            shell_block: vec!["rm -rf".into()],
            ..Capabilities::default()
        })
    }

    #[test]
    fn restrictive_capabilities_refuse_out_of_scope_and_permit_in_scope() {
        let guard = restrictive_guard();
        assert!(guard.check_path("../Cargo.toml", true).is_err());
        assert!(
            guard.check_path("docs/readme.md", true).is_err(),
            "read-only spec"
        );
        assert!(guard.check_net("evil.example.net", Some(80)).is_err());
        assert!(guard.check_shell("curl").is_err());
        assert!(
            guard.check_shell("rm").is_err(),
            "blocklist wins over the allowlist"
        );
        assert!(guard.check_path("src/lib.rs", true).is_ok());
        assert!(guard.check_path("docs/readme.md", false).is_ok());
        assert!(guard.check_net("api.github.com", Some(443)).is_ok());
        assert!(guard.check_shell("cargo").is_ok());
    }

    #[test]
    fn report_payload_checkpoint_accepts_todays_fields() {
        assert_eq!(
            enforce_report_payload(
                Some(&restrictive_guard()),
                "fixed the flaky test in src/lib.rs",
                Some("https://github.com/acme/widgets/pull/12"),
                Some("details: see src/lib.rs and docs/readme.md"),
            ),
            Ok(())
        );
    }

    #[test]
    fn missing_capabilities_fail_open_at_the_tool_layer() {
        assert_eq!(
            enforce_report_payload(None, "summary", Some("https://github.com/x/y/pull/1"), None),
            Ok(())
        );
        assert!(CapabilityGuard::new(Capabilities::default())
            .check_path("src/lib.rs", false)
            .is_err());
    }

    #[test]
    fn refusals_carry_the_phoenix_mapped_reason() {
        use phoenix_core::ErrorClass;
        let violation = restrictive_guard()
            .check_path("../Cargo.toml", true)
            .unwrap_err();
        let mapped = PhoenixError::from(violation);
        assert_eq!(mapped.class(), ErrorClass::Permission);
        let message = mapped.to_string();
        assert!(message.contains("permission denied"), "{message}");
        assert!(message.contains("../Cargo.toml"), "{message}");
        let budget = PhoenixError::from(CapabilityViolation::Budget {
            dimension: crate::tools::enforce::BUDGET_TURNS.into(),
        });
        assert_eq!(budget.class(), ErrorClass::Budget);
    }
}
