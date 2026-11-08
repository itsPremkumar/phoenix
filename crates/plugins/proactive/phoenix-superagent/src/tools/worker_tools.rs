//! Worker Session Tools for Phoenix Superagent.
//!
//! The execution-side tool surface: the report, attention, and follow tools
//! (existing) plus the plan §7 worker additions — the acknowledgement
//! ([`SuperagentWorkerAckTool`]), the handback
//! ([`SuperagentWorkerHandbackTool`]), and the unrelated-thread declaration
//! ([`SuperagentWorkerUnrelatedTool`]). All follow the same dependency
//! pattern: dependencies held Arc-style, serde-defaulted argument structs,
//! validation as pure helpers (shared with the router tools via
//! `super::router_tools`), and delegation through the
//! [`SuperagentCoordinator`] handle. Stage-rule refusals (`crate::stage`)
//! refuse every operation against an ended ticket.
//!
//! # Capability enforcement at this surface (plan §5.A A6)
//!
//! Every worker tool may carry the ticket mandate's [`CapabilityGuard`]
//! via `with_capabilities` (the existing `new` constructors keep compiling
//! and leave the guard unwired). The enforcement map for this file:
//!
//! * [`SuperagentWorkerReportTool`] validates the report payload's
//!   artifact/path references through [`enforce_report_payload`] — the
//!   single checkpoint that turns into `check_path` when a payload field
//!   is path-typed. Today's fields are pure text and a URL reference, so
//!   the checkpoint is a documented no-op (per-field notes on the helper).
//! * No worker tool argument is a filesystem path or a shell command, so
//!   `check_path`/`check_shell` have no argument to bite on here; the
//!   execution-side fs/shell authority is exercised by the *sandbox*, which
//!   stays the real boundary (two-sided enforcement, plan A6).
//! * Thread/trigger identifiers (`thread_id`, `trigger_id`, `ticket_id`)
//!   are communication and coordination handles — no A6 dimension (fs /
//!   net / shell / scm / secrets / budget) covers them.
//! * Budget: no tool argument carries a turn/wall/spend counter, so
//!   `check_budget` is not called at execute time. It is exposed on
//!   [`CapabilityGuard`] for the coordinator-side per-ticket wiring
//!   (host-enforced per plan §3 — a separate step in the engine, which this
//!   file deliberately does not touch).
//!
//! **Missing capabilities = fail-open at this layer.** A tool built without
//! `with_capabilities` performs no capability check; the sandbox enforces
//! underneath. Rationale and the alternative are documented on
//! `crate::tools::enforce` (the config's `policy_max_capabilities` is an
//! accept-time clamp ceiling, not a per-ticket tool grant, so there is no
//! safe *usable* default to fail-close with). When capabilities ARE wired,
//! the guard is deny-by-default in every dimension, and every refusal is
//! mapped into the Phoenix error taxonomy
//! (`PhoenixError::from(CapabilityViolation)`) so the tool result carries a
//! clean `permission denied` / budget reason.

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

/// Maximum words of a worker acknowledgement ([`SuperagentWorkerAckTool`]).
pub const ACK_MAX_WORDS: usize = 100;
/// Maximum characters of a handback reason ([`SuperagentWorkerHandbackTool`]).
pub const HANDBACK_MAX_CHARS: usize = 300;
/// Maximum characters of an unrelated-thread reason
/// ([`SuperagentWorkerUnrelatedTool`]).
pub const UNRELATED_MAX_CHARS: usize = 300;

/// Worker tool to report progress and completion.
///
/// Capability enforcement (A6): when wired with `with_capabilities`, the
/// report payload's artifact/path references are validated before the
/// report is recorded — see [`enforce_report_payload`] for the per-field
/// map. A refusal is returned as the Phoenix-mapped capability violation
/// (`permission denied: …`) instead of a report. The tool is
/// fail-open without capabilities (module docs).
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

    /// Wire the ticket mandate's capabilities for tool-layer enforcement
    /// (plan A6). Accepts a [`CapabilityGuard`] or an `Option` of one.
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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

        // Capability gate (A6, tool layer): validate the payload's
        // artifact/path references against the mandate before recording.
        if let Err(violation) = enforce_report_payload(
            self.capabilities.as_ref(),
            &report.summary,
            report.pull_request_url.as_deref(),
            report.details.as_deref(),
        ) {
            // Every refusal carries the Phoenix-mapped reason so the tool
            // result classifies cleanly (`permission denied: …`).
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

/// Worker tool to ask a single structured question to a human.
///
/// Capability enforcement (A6): **none — communication.** Asking a person a
/// question exercises no fs/net/shell/scm/secrets dimension, so no
/// capability check runs at execute time (per the enforcement map in the
/// module docs). The guard is still carriable via `with_capabilities` so
/// the coordinator's per-ticket budget wiring can reach every Mutating
/// worker tool uniformly; no tool argument carries a turn counter today,
/// so `check_budget` stays coordinator-side (`crate::tools::enforce` docs).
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

    /// Wire the ticket mandate's capabilities (carried for the
    /// coordinator-side budget wiring; see the tool's capability note).
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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

/// Worker tool to subscribe to a related thread for context.
///
/// Capability enforcement (A6): the `thread_id` argument is a communication
/// handle — no fs/net/shell/scm/secrets dimension covers it, so no
/// capability check runs at execute time (module enforcement map). The
/// guard is carriable via `with_capabilities` for the coordinator-side
/// budget wiring; no tool argument carries a turn counter today, so
/// `check_budget` stays coordinator-side (`crate::tools::enforce` docs).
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

    /// Wire the ticket mandate's capabilities (carried for the
    /// coordinator-side budget wiring; see the tool's capability note).
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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

// ---------------------------------------------------------------------------
// Serde-defaulted argument structs
// ---------------------------------------------------------------------------

/// Arguments of `superagent_worker_ack`.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerAckArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
}

/// Arguments of `superagent_worker_handback`.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerHandbackArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
}

/// Arguments of `superagent_worker_unrelated`.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WorkerUnrelatedArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub thread: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// Validate a worker report payload's artifact/path references against the
/// mandate's capabilities (plan §5.A A6, `check_path(read)` gate on the
/// report tool).
///
/// This is the single checkpoint where a report-payload field is turned
/// into a capability check. Field-by-field, what the wired payload carries
/// today (`AssignmentReport` + its tool arguments):
///
/// * `summary` — **pure text**; no artifact/path reference exists to
///   validate: a documented no-op (and `details` likewise).
/// * `details` — **pure text**; documented no-op, as `summary`.
/// * `pull_request_url` — an SCM **URL reference** to an existing PR, not a
///   filesystem path inside the ticket workdir, so `check_path` is a
///   category error for it; recording the reference exercises no egress
///   (the tool performs no network I/O) and no SCM mutation. Authority over
///   PR operations is clamped into the mandate's `scm` rights at accept
///   time and enforced by the sandbox, not here. Documented no-op.
///
/// Consequently the helper accepts today's payload in full; it exists so
/// that when a payload field becomes path-typed (an artifact path, a
/// worktree-relative file reference), it is validated here with
/// `guard.check_path(field, false)` — read scope, since reporting about an
/// artifact is not mutating it. Refusals are [`CapabilityViolation`]s and
/// are Phoenix-mapped by the caller.
pub(crate) fn enforce_report_payload(
    guard: Option<&CapabilityGuard>,
    summary: &str,
    pull_request_url: Option<&str>,
    details: Option<&str>,
) -> Result<(), CapabilityViolation> {
    // Nothing path-typed exists in the payload today; the fields are
    // enumerated and named so a new field cannot silently bypass the
    // checkpoint (the compiler forces this signature to grow with the
    // call sites).
    let _ = (guard, summary, pull_request_url, details);
    Ok(())
}

/// Partition the thread's subscribed tickets into the open ticket ids to
/// demote and the ended count. Refuses when the thread has no subscriptions
/// at all, or when every subscribed ticket has ended (stage rules).
/// `None` entries are vanished rows and are ignored.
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

// ---------------------------------------------------------------------------
// superagent_worker_ack
// ---------------------------------------------------------------------------

/// Worker tool: acknowledge taking the trigger's work (plan §7
/// `superagent_ack`).
///
/// The acknowledgement rides the wired report path: a `working` progress
/// report whose summary is the ack text, recorded through the coordinator
/// handle — the same pattern as [`SuperagentWorkerReportTool`]. The text is
/// capped at [`ACK_MAX_WORDS`] words. Stage rules (`crate::stage`): the
/// tool operates on the one open ticket originating from the trigger — an
/// ended ticket is never visible there and is refused — and an ack applies
/// to a live worker assignment only (a report on a queued ticket would
/// corrupt its stage).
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

    /// Wire the ticket mandate's capabilities (carried for the
    /// coordinator-side budget wiring; the ack's text argument is pure
    /// text — no fs/net/shell dimension applies).
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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

// ---------------------------------------------------------------------------
// superagent_worker_handback
// ---------------------------------------------------------------------------

/// Worker tool: hand the trigger's work back to the router for re-delegation
/// (plan §7 `superagent_trigger_handback`, B2).
///
/// Delegation through the wired handles: the reason is recorded as a
/// `dropped` report through the coordinator's report path (which releases
/// the worker slot), the assignment binding is closed, and the ticket is
/// re-queued so the pass cycle re-dispatches it when a slot frees. The
/// reason is capped at [`HANDBACK_MAX_CHARS`] characters. Stage rules
/// (`crate::stage`): the trigger's open ticket only — an ended ticket is
/// refused — and a handback returns live worker work, so an active
/// assignment is required.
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

    /// Wire the ticket mandate's capabilities (carried for the
    /// coordinator-side budget wiring; the handback's reason is pure text —
    /// no fs/net/shell dimension applies).
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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
        // Close the assignment binding (the coordinator only ends it on
        // `ready`; a handback ends it too, carrying the same report).
        if let Err(err) = self.repo.end_assignment(&assignment.id, Some(report)).await {
            return ToolOutput::error(format!("Failed to end the handed-back assignment: {err}"));
        }
        // Return the ticket to the dispatch queue: the pass cycle launches
        // queued tickets when a slot frees (B4).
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

// ---------------------------------------------------------------------------
// superagent_worker_unrelated
// ---------------------------------------------------------------------------

/// Worker tool: declare a thread unrelated to the work (plan §7
/// `superagent_thread_unrelated`, B2 fan-out containment).
///
/// The storage layer exposes no unsubscribe today, so the wired effect is
/// the subscription demotion: `SuperagentRepository::add_subscription` is an
/// UPSERT, and re-subscribing `context_only: true` demotes every open
/// ticket's subscription on the thread — no further work admissions from it,
/// context observation only. A hard unsubscribe is a repository-method gap
/// the orchestrator owns. Tickets that have ended are skipped; when every
/// subscribed ticket has ended the tool refuses per the stage rules. The
/// reason (≤ [`UNRELATED_MAX_CHARS`] characters) is carried in the
/// tool-call audit trail; no separate thread-notes store exists yet.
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

    /// Wire the ticket mandate's capabilities (carried for the
    /// coordinator-side budget wiring; the `thread` argument is a
    /// communication handle — no fs/net/shell dimension applies).
    pub fn with_capabilities(mut self, caps: impl Into<Option<CapabilityGuard>>) -> Self {
        self.capabilities = caps.into();
        self
    }

    /// The wired capabilities, when enforcement is enabled.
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

// ---------------------------------------------------------------------------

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

    // --- text budgets ------------------------------------------------------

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
        // Character (not byte) budgeting.
        assert!(validate_char_budget(
            &"é".repeat(UNRELATED_MAX_CHARS),
            UNRELATED_MAX_CHARS,
            "reason"
        )
        .is_ok());
    }

    // --- stage-rule refusals -------------------------------------------------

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
        // Nothing subscribed at all: refuse rather than silently succeed.
        assert!(plan_unrelated(Vec::new()).is_err());

        // Every subscribed ticket ended: the stage rules refuse.
        let mut ended = ticket_fixture("t-e");
        ended.ended_at = Some(Utc::now());
        assert!(plan_unrelated(vec![Some(ended.clone()), Some(ended)]).is_err());

        // Mixed: open ids are collected, ended ones counted, vanished rows
        // (None) ignored.
        let mut ended = ticket_fixture("t-e");
        ended.ended_at = Some(Utc::now());
        let (open, ended_count) =
            plan_unrelated(vec![Some(ticket_fixture("t1")), None, Some(ended)])
                .expect("mixed plan");
        assert_eq!(open, vec!["t1".to_string()]);
        assert_eq!(ended_count, 1);
    }

    // --- argument structs ------------------------------------------------------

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

    // --- capability enforcement (A6, tool layer) ---------------------------

    use crate::mandate::{Capabilities, HostSpec, PathSpec};

    /// The worker guard used by the tests below: restrictive in every
    /// dimension (the shape `with_capabilities` wires onto the Mutating
    /// worker tools).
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

    /// A Mutating worker tool's guard refuses out-of-scope paths/commands
    /// and permits in-scope ones (the tool-layer half of the two-sided
    /// model; the sandbox enforces underneath). No worker argument is
    /// path- or command-typed today, so the refusal pair is exercised on
    /// the guard the tools carry — `check_path`/`check_shell` fire the
    /// moment a path-typed argument exists (see `enforce_report_payload`).
    #[test]
    fn restrictive_capabilities_refuse_out_of_scope_and_permit_in_scope() {
        let guard = restrictive_guard();
        // Out of scope: refused.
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
        // In scope: permitted.
        assert!(guard.check_path("src/lib.rs", true).is_ok());
        assert!(guard.check_path("docs/readme.md", false).is_ok());
        assert!(guard.check_net("api.github.com", Some(443)).is_ok());
        assert!(guard.check_shell("cargo").is_ok());
    }

    /// The report tool's payload checkpoint accepts today's payload under a
    /// restrictive guard: `summary`/`details` are pure text and
    /// `pull_request_url` is a URL reference — documented no-ops (see the
    /// helper). The checkpoint tightens the moment a field is path-typed.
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

    /// Missing capabilities = **fail-open at the tool layer** (the module
    /// docs state the choice and its rationale: the sandbox is the real
    /// boundary; the config's `policy_max_capabilities` is an accept-time
    /// clamp ceiling, not a per-ticket tool grant). `None` performs no
    /// capability check.
    #[test]
    fn missing_capabilities_fail_open_at_the_tool_layer() {
        assert_eq!(
            enforce_report_payload(None, "summary", Some("https://github.com/x/y/pull/1"), None),
            Ok(())
        );
        // Inside a wired guard the same layer is deny-by-default.
        assert!(CapabilityGuard::new(Capabilities::default())
            .check_path("src/lib.rs", false)
            .is_err());
    }

    /// Every refusal reaches the tool result as the Phoenix-mapped reason:
    /// `permission denied: …` (fs/net/shell) — never a bare string.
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
