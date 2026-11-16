use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::PhoenixTool;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::domain::model::{Assignment, AssignmentStatus, Ticket};
use crate::domain::stage::{ReportStatus, TicketStage};
use crate::engine::SuperagentCoordinator;
use crate::outbox::OutboxQueue;
use crate::policy::{PolicySnapshot, RuleSet};
use crate::receipts::{Outbox, OutboxReceipt, ReceiptStatus};
use crate::stage::{can_retry, ticket_stage, AssignmentState, Outcome, ReportState, TicketView};
use crate::storage::SuperagentRepository;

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
        let reason = arguments["reason"].as_str().unwrap_or("No reason provided");

        match action {
            "accept" => {
                match self.coordinator.route_existing_trigger(trigger_id).await {
                    Ok(Some(ticket_id)) => ToolOutput::ok(format!(
                        "Successfully created ticket {ticket_id} for trigger {trigger_id}"
                    )),
                    Ok(None) => ToolOutput::ok("Trigger was observed or ignored under the current gate/policy; no work was authorized."),
                    Err(err) => ToolOutput::error(format!("Failed to accept work: {err}")),
                }
            }
            "stop" => {
                if let Some(ticket_id) = arguments["ticket_id"].as_str() {
                    match self.coordinator.stop_from_trigger(ticket_id, trigger_id, reason).await {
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

const CONTEXT_INSTRUCTION_PREVIEW_CHARS: usize = 240;
const TRIGGER_PREVIEW_CHARS: usize = 280;
const CONTEXT_TICKET_LIMIT: usize = 20;
const THREAD_TICKET_SCAN_LIMIT: usize = 50;
const TICKETS_PAGE_SIZE: usize = 5;
pub const NOTE_MAX_WORDS: usize = 100;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TriggerCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub external_event_id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub actor_name: String,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(default)]
    pub addressed: bool,
    #[serde(default)]
    pub text_preview: String,
    #[serde(default)]
    pub payload: Value,
}

#[async_trait]
pub trait EvalReadModel: Send + Sync {
    async fn get_trigger_card(&self, trigger_id: &str) -> Result<Option<TriggerCard>, String>;

    async fn thread_tickets(&self, thread_id: &str) -> Result<Vec<Ticket>, String>;
}

pub struct EngineEvalReadModel {
    repo: SuperagentRepository,
}

impl EngineEvalReadModel {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }
}

fn safe_record_id(id: &str) -> Result<&str, String> {
    if id.trim().is_empty() {
        return Err("record id is required".into());
    }
    if id.contains('`') || id.contains('\\') || id.contains('\n') {
        return Err("record id contains unsupported characters".into());
    }
    Ok(id)
}

#[async_trait]
impl EvalReadModel for EngineEvalReadModel {
    async fn get_trigger_card(&self, trigger_id: &str) -> Result<Option<TriggerCard>, String> {
        let id = safe_record_id(trigger_id)?;
        let Some(decoded) = self.repo.get_trigger(id).await? else {
            return Ok(None);
        };
        Ok(Some(TriggerCard {
            id: decoded.id,
            thread_id: decoded.thread_id,
            external_event_id: decoded.external_event_id,
            actor: decoded.sender_id,
            actor_name: decoded.sender_name,
            is_bot: decoded.is_bot,
            addressed: decoded.addresses_agent,
            text_preview: text_preview_from_payload(&decoded.payload),
            payload: decoded.payload,
        }))
    }

    async fn thread_tickets(&self, thread_id: &str) -> Result<Vec<Ticket>, String> {
        let ids = self
            .repo
            .get_subscribed_tickets_for_thread(thread_id)
            .await?;
        let mut tickets = Vec::new();
        for ticket_id in ids.into_iter().take(THREAD_TICKET_SCAN_LIMIT) {
            if let Some(ticket) = self.repo.get_ticket(&ticket_id).await? {
                if ticket.is_open() {
                    tickets.push(ticket);
                }
            }
        }
        Ok(tickets)
    }
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

pub fn validate_word_budget(text: &str, max_words: usize, field: &str) -> Result<(), String> {
    let words = word_count(text);
    if words > max_words {
        Err(format!(
            "{field} is {words} words; the limit is {max_words}"
        ))
    } else {
        Ok(())
    }
}

pub fn validate_char_budget(text: &str, max_chars: usize, field: &str) -> Result<(), String> {
    let chars = text.chars().count();
    if chars > max_chars {
        Err(format!(
            "{field} is {chars} characters; the limit is {max_chars}"
        ))
    } else {
        Ok(())
    }
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    phoenix_utils::text::truncate_chars_ellipsis(text, max)
}

pub fn text_preview_from_payload(payload: &Value) -> String {
    const TEXT_KEYS: &[&str] = &["text", "body", "title", "content", "comment", "message"];
    let raw = TEXT_KEYS
        .iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_str))
        .map(ToString::to_string)
        .unwrap_or_else(|| payload.to_string());
    truncate_chars(&raw, TRIGGER_PREVIEW_CHARS)
}

pub fn parse_cursor(cursor: &Option<String>) -> Result<Option<usize>, String> {
    match cursor {
        None => Ok(None),
        Some(raw) => raw
            .trim()
            .parse::<usize>()
            .map(Some)
            .map_err(|_| format!("cursor {raw:?} is not a valid page index")),
    }
}

pub fn page_slice<T: Clone>(
    items: &[T],
    cursor: Option<usize>,
    page_size: usize,
) -> (Vec<T>, Option<String>) {
    let start = cursor.unwrap_or(0).min(items.len());
    let end = (start + page_size).min(items.len());
    let next = (end < items.len()).then(|| end.to_string());
    (items[start..end].to_vec(), next)
}

pub fn ticket_view_from(ticket: &Ticket, assignment: Option<&Assignment>) -> TicketView {
    TicketView {
        ended: ticket.ended_at.map(|_| {
            (
                ticket
                    .end_reason
                    .clone()
                    .unwrap_or_else(|| "ended".to_string()),
                Outcome::Completed,
            )
        }),
        delivery_failed: matches!(ticket.stage, TicketStage::DeliveryFailed),
        attention_open: ticket.active_attention.is_some(),
        approval_pending: false,
        latest_report: ticket
            .latest_report
            .as_ref()
            .map(|report| report_state(report.status)),
        human_message_since_report: false,
        assignment_state: assignment.map(|assignment| match assignment.status {
            AssignmentStatus::Pending => AssignmentState::Pending,
            AssignmentStatus::Running => AssignmentState::Running,
            AssignmentStatus::Ended => AssignmentState::Ended,
        }),
    }
}

pub fn report_state(status: ReportStatus) -> ReportState {
    match status {
        ReportStatus::Ready => ReportState::Ready,
        ReportStatus::Waiting => ReportState::Waiting,
        ReportStatus::Blocked => ReportState::Blocked,
        ReportStatus::Failed => ReportState::Failed,
        ReportStatus::Working => ReportState::Progress,
        ReportStatus::Dropped => ReportState::Dropped,
    }
}

pub fn refuse_ended(ticket: &Ticket) -> Result<(), String> {
    let view = ticket_view_from(ticket, None);
    if view.ended.is_some() {
        Err(format!(
            "ticket {} is ended ({:?}); the stage rules refuse this operation — revival is a resumption, not a retry",
            ticket.id,
            ticket
                .end_reason
                .clone()
                .unwrap_or_else(|| "no reason recorded".to_string())
        ))
    } else {
        Ok(())
    }
}

async fn find_open_tickets_for_trigger(
    repo: &SuperagentRepository,
    trigger_id: &str,
) -> Result<Vec<Ticket>, String> {
    let open = repo.list_open_tickets().await?;
    Ok(open
        .into_iter()
        .filter(|ticket| ticket.origin_trigger_id == trigger_id)
        .collect())
}

pub(crate) async fn resolve_unique_open_ticket_for_trigger(
    repo: &SuperagentRepository,
    trigger_id: &str,
) -> Result<Ticket, String> {
    let found = find_open_tickets_for_trigger(repo, trigger_id).await?;
    match found.len() {
        0 => Err(format!(
            "no open ticket originates from trigger {trigger_id} (ended tickets are excluded)"
        )),
        1 => Ok(found.into_iter().next().expect("exactly one")),
        n => Err(format!(
            "{n} open tickets originate from trigger {trigger_id}; pass ticket_id to disambiguate"
        )),
    }
}

pub fn sanitize_slug(raw: &str) -> String {
    let lowered = raw.trim().to_lowercase();
    let cleaned: String = lowered
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let collapsed = cleaned
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let truncated: String = collapsed.chars().take(48).collect();
    if truncated.is_empty() {
        "task".to_string()
    } else {
        truncated
    }
}

pub(crate) fn null_as_default<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: serde::Deserialize<'de> + Default,
    D: serde::Deserializer<'de>,
{
    let value: Option<T> = serde::Deserialize::deserialize(deserializer)?;
    Ok(value.unwrap_or_default())
}

pub(crate) fn parse_args<T: serde::de::DeserializeOwned + Default>(
    arguments: &Value,
) -> Result<T, String> {
    if arguments.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(arguments.clone()).map_err(|e| format!("invalid arguments: {e}"))
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct EvalToolArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct EvalReadToolArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub resource: String,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DecideDirection {
    #[serde(default, deserialize_with = "null_as_default")]
    pub implementation_requested: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub target_basis: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub requires_design_decision: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct EvalDecideToolArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub decision: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub matched_rules: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub direction: DecideDirection,
    #[serde(default, deserialize_with = "null_as_default")]
    pub intent_evidence: String,
    pub scope: Option<String>,
    pub worktree_name: Option<String>,
    pub acknowledgement: Option<String>,
    #[serde(default)]
    pub policy_version: Option<String>,
    #[serde(default)]
    pub rule_verdicts: Vec<RuleVerdict>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RuleVerdict {
    #[serde(default)]
    pub rule_id: String,
    #[serde(default)]
    pub matched: bool,
    #[serde(default)]
    pub evidence: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct TicketIdArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub ticket_id: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct TicketNoteArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub ticket_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ReplyArgs {
    #[serde(default, deserialize_with = "null_as_default")]
    pub ticket_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub trigger_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub purpose: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
}

pub struct SuperagentEvalTool {
    read_model: Arc<dyn EvalReadModel>,
    snapshot: Arc<PolicySnapshot>,
    policy_repo: Option<SuperagentRepository>,
}

impl SuperagentEvalTool {
    pub fn new(read_model: Arc<dyn EvalReadModel>, snapshot: Arc<PolicySnapshot>) -> Self {
        Self {
            read_model,
            snapshot,
            policy_repo: None,
        }
    }

    pub fn with_policy_repository(mut self, repo: SuperagentRepository) -> Self {
        self.policy_repo = Some(repo);
        self
    }
}

#[async_trait]
impl PhoenixTool for SuperagentEvalTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_eval",
            "Reads the assessment context for one trigger: the trigger card, the thread's open tickets, and the policy version with its enabled rules. Acceptance instructions are prompt-side; record the verdict with superagent_eval_decide (exactly one verdict per enabled rule).",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" }
                },
                "required": ["trigger_id"]
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 16_384;
        spec.categories = vec![
            "orchestration".into(),
            "routing".into(),
            "assessment".into(),
        ];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<EvalToolArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.trigger_id.trim().is_empty() {
            return ToolOutput::error("trigger_id is required");
        }

        let card = match self.read_model.get_trigger_card(&args.trigger_id).await {
            Ok(Some(card)) => card,
            Ok(None) => return ToolOutput::error(format!("trigger {} not found", args.trigger_id)),
            Err(err) => return ToolOutput::error(err),
        };
        let tickets = match self.read_model.thread_tickets(&card.thread_id).await {
            Ok(tickets) => tickets,
            Err(err) => return ToolOutput::error(err),
        };

        let snapshot = match &self.policy_repo {
            Some(repo) => match repo.get_active_policy().await {
                Ok(policy) => Arc::new(crate::engine::eval::policy_snapshot_from_domain(
                    &policy.unwrap_or_default(),
                )),
                Err(error) => return ToolOutput::error(error),
            },
            None => self.snapshot.clone(),
        };
        ToolOutput::ok(format!(
            "Assessment context for trigger {}: {} enabled policy rule(s), {} open ticket(s) on thread {}.",
            args.trigger_id,
            snapshot.rules.enabled().count(),
            tickets.len(),
            card.thread_id
        ))
        .with_structured(build_eval_context(&card, &tickets, &snapshot))
    }
}

pub fn build_eval_context(
    card: &TriggerCard,
    tickets: &[Ticket],
    snapshot: &PolicySnapshot,
) -> Value {
    let thread_tickets: Vec<Value> = tickets
        .iter()
        .take(CONTEXT_TICKET_LIMIT)
        .map(|ticket| {
            let view = ticket_view_from(ticket, None);
            let stage = ticket_stage(&view);
            json!({
                "id": ticket.id,
                "slug": ticket.short_slug,
                "title": ticket.title,
                "origin_trigger_id": ticket.origin_trigger_id,
                "stage": stage.as_str(),
                "waiting_for_person": stage.is_waiting_for_person(),
                "ended": view.ended.is_some(),
            })
        })
        .collect();

    let enabled_rules: Vec<Value> = snapshot
        .rules
        .enabled()
        .map(|rule| {
            json!({
                "id": rule.id,
                "name": rule.name,
                "mode": rule.mode.as_str(),
                "instruction": truncate_chars(&rule.instruction, CONTEXT_INSTRUCTION_PREVIEW_CHARS),
            })
        })
        .collect();

    json!({
        "trigger": {
            "id": card.id,
            "actor": card.actor,
            "actor_name": card.actor_name,
            "is_bot": card.is_bot,
            "addressed": card.addressed,
            "thread": card.thread_id,
            "external_event_id": card.external_event_id,
            "text_preview": card.text_preview,
        },
        "thread_tickets": thread_tickets,
        "thread_tickets_total": tickets.len(),
        "policy": {
            "version": snapshot.version.as_str(),
            "paused": snapshot.paused,
            "enabled_rules": enabled_rules,
        },
        "acceptance": {
            "note": "acceptance instructions are prompt-side; record the verdict with superagent_eval_decide",
            "rule": "exactly one verdict per enabled rule (A3): matched_rules lists the rules that matched; an explicit ignore covers the rest",
        },
    })
}

pub struct SuperagentEvalReadTool {
    read_model: Arc<dyn EvalReadModel>,
}

impl SuperagentEvalReadTool {
    pub fn new(read_model: Arc<dyn EvalReadModel>) -> Self {
        Self { read_model }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentEvalReadTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_eval_read",
            "Bounded expandable reads over an assessment's repo-backed resources: 'trigger' returns the full trigger card and payload, 'tickets' pages the thread's open tickets (pass the returned cursor to continue).",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" },
                    "resource": {
                        "type": "string",
                        "enum": ["trigger", "tickets"]
                    },
                    "cursor": { "type": "string" }
                },
                "required": ["trigger_id", "resource"]
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 16_384;
        spec.categories = vec![
            "orchestration".into(),
            "routing".into(),
            "assessment".into(),
        ];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<EvalReadToolArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.trigger_id.trim().is_empty() {
            return ToolOutput::error("trigger_id is required");
        }
        let cursor = match parse_cursor(&args.cursor) {
            Ok(cursor) => cursor,
            Err(err) => return ToolOutput::error(err),
        };

        let card = match self.read_model.get_trigger_card(&args.trigger_id).await {
            Ok(Some(card)) => card,
            Ok(None) => return ToolOutput::error(format!("trigger {} not found", args.trigger_id)),
            Err(err) => return ToolOutput::error(err),
        };

        match args.resource.as_str() {
            "trigger" => ToolOutput::ok(format!(
                "Trigger {} card with full payload (thread {}).",
                args.trigger_id, card.thread_id
            ))
            .with_structured(json!({
                "trigger_id": args.trigger_id,
                "resource": "trigger",
                "card": {
                    "id": card.id,
                    "thread": card.thread_id,
                    "external_event_id": card.external_event_id,
                    "actor": card.actor,
                    "actor_name": card.actor_name,
                    "is_bot": card.is_bot,
                    "addressed": card.addressed,
                    "text_preview": card.text_preview,
                },
                "payload": card.payload,
            })),
            "tickets" => {
                let tickets = match self.read_model.thread_tickets(&card.thread_id).await {
                    Ok(tickets) => tickets,
                    Err(err) => return ToolOutput::error(err),
                };
                let (page, next_cursor) = page_slice(&tickets, cursor, TICKETS_PAGE_SIZE);
                let page_items: Vec<Value> = page
                    .iter()
                    .map(|ticket| {
                        let view = ticket_view_from(ticket, None);
                        let stage = ticket_stage(&view);
                        json!({
                            "id": ticket.id,
                            "slug": ticket.short_slug,
                            "title": ticket.title,
                            "origin_trigger_id": ticket.origin_trigger_id,
                            "stage": stage.as_str(),
                            "ended": view.ended.is_some(),
                        })
                    })
                    .collect();
                ToolOutput::ok(format!(
                    "Thread {} tickets: showing {} of {} (cursor {}).",
                    card.thread_id,
                    page_items.len(),
                    tickets.len(),
                    args.cursor.as_deref().unwrap_or("0")
                ))
                .with_structured(json!({
                    "trigger_id": args.trigger_id,
                    "thread": card.thread_id,
                    "resource": "tickets",
                    "total": tickets.len(),
                    "tickets": page_items,
                    "next_cursor": next_cursor,
                }))
            }
            other => ToolOutput::error(format!(
                "unknown resource {other:?}; available: trigger, tickets"
            )),
        }
    }
}

pub fn direction_is_settled(direction: &DecideDirection) -> bool {
    direction.implementation_requested
        && !direction.requires_design_decision
        && !direction.target_basis.trim().is_empty()
        && !direction.evidence.trim().is_empty()
}

pub fn validate_eval_decision(rules: &RuleSet, args: &EvalDecideToolArgs) -> Result<(), String> {
    if args.trigger_id.trim().is_empty() {
        return Err("trigger_id is required".into());
    }
    if !matches!(
        args.decision.as_str(),
        "accept" | "ignore" | "stop" | "unavailable"
    ) {
        return Err(format!(
            "decision must be one of accept|ignore|stop|unavailable, got {:?}",
            args.decision
        ));
    }

    let mut seen = std::collections::BTreeSet::new();
    for rule_id in &args.matched_rules {
        if !seen.insert(rule_id.as_str()) {
            return Err(format!(
                "matched_rules contains a duplicate entry for {rule_id:?}; one verdict per rule"
            ));
        }
        match rules.find(rule_id) {
            None => {
                return Err(format!(
                    "matched rule {rule_id:?} is not in the current policy rule set"
                ))
            }
            Some(rule) if !rule.enabled => {
                return Err(format!(
                    "matched rule {rule_id:?} is disabled; verdicts cover enabled rules only"
                ))
            }
            Some(_) => {}
        }
    }

    match args.decision.as_str() {
        "accept" => {
            if args.matched_rules.is_empty() {
                return Err(
                    "accept requires at least one matched rule; record an explicit ignore when nothing matched"
                        .into(),
                );
            }
            if !direction_is_settled(&args.direction) {
                return Err(
                    "accept requires a settled direction: implementation_requested=true, requires_design_decision=false, and non-empty target_basis and evidence"
                        .into(),
                );
            }
            if args.intent_evidence.trim().is_empty() {
                return Err("accept requires non-empty intent_evidence".into());
            }
            if args
                .worktree_name
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                return Err("accept requires a worktree_name for the isolated workdir".into());
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn validate_full_rule_decision(
    snapshot: &PolicySnapshot,
    args: &EvalDecideToolArgs,
) -> Result<(), String> {
    validate_eval_decision(&snapshot.rules, args)?;
    if args.policy_version.as_deref() != Some(snapshot.version.as_str()) {
        return Err("assessment policy seal is missing or stale".into());
    }
    if !matches!(args.decision.as_str(), "accept" | "ignore" | "unavailable") {
        return Err("a semantic assessment cannot stop another ticket".into());
    }
    let expected: std::collections::BTreeSet<_> = snapshot
        .rules
        .enabled()
        .map(|rule| rule.id.as_str())
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut matched = std::collections::BTreeSet::new();
    for verdict in &args.rule_verdicts {
        if !expected.contains(verdict.rule_id.as_str()) || !seen.insert(verdict.rule_id.as_str()) {
            return Err("rule verdicts contain a duplicate, disabled or unknown rule".into());
        }
        if verdict.evidence.trim().is_empty() || verdict.evidence.chars().count() > 1200 {
            return Err(
                "every rule verdict requires bounded explicit evidence, including non-matches"
                    .into(),
            );
        }
        if verdict.matched {
            matched.insert(verdict.rule_id.as_str());
        }
    }
    if seen != expected {
        return Err("assessment requires exactly one verdict for every enabled rule".into());
    }
    if matched != args.matched_rules.iter().map(String::as_str).collect() {
        return Err("matched_rules disagrees with the full rule verdicts".into());
    }
    if args
        .scope
        .as_ref()
        .is_some_and(|scope| scope.chars().count() > 1500)
        || args
            .acknowledgement
            .as_ref()
            .is_some_and(|ack| word_count(ack) > 100)
        || args.intent_evidence.chars().count() > 4000
        || args.direction.evidence.chars().count() > 1200
        || args.direction.target_basis.chars().count() > 1500
    {
        return Err(
            "assessment direction, scope, evidence or acknowledgement exceeds its budget".into(),
        );
    }
    Ok(())
}

fn decision_json(args: &EvalDecideToolArgs) -> Value {
    json!({
        "trigger_id": args.trigger_id,
        "decision": args.decision,
        "matched_rules": args.matched_rules,
        "direction": {
            "implementation_requested": args.direction.implementation_requested,
            "target_basis": args.direction.target_basis,
            "requires_design_decision": args.direction.requires_design_decision,
            "evidence": args.direction.evidence,
        },
        "intent_evidence": args.intent_evidence,
        "scope": args.scope,
        "worktree_name": args.worktree_name,
        "acknowledgement": args.acknowledgement,
        "policy_version": args.policy_version,
        "rule_verdicts": args.rule_verdicts,
    })
}

pub struct SuperagentEvalDecideTool {
    read_model: Arc<dyn EvalReadModel>,
    coordinator: Arc<SuperagentCoordinator>,
    snapshot: Arc<PolicySnapshot>,
    full_verdicts: bool,
    capture: Option<Arc<std::sync::Mutex<Option<EvalDecideToolArgs>>>>,
}

impl SuperagentEvalDecideTool {
    pub fn new(
        read_model: Arc<dyn EvalReadModel>,
        coordinator: Arc<SuperagentCoordinator>,
        snapshot: Arc<PolicySnapshot>,
    ) -> Self {
        Self {
            read_model,
            coordinator,
            snapshot,
            full_verdicts: false,
            capture: None,
        }
    }

    pub fn with_full_verdicts(mut self) -> Self {
        self.full_verdicts = true;
        self
    }

    pub fn capture_only(
        mut self,
        capture: Arc<std::sync::Mutex<Option<EvalDecideToolArgs>>>,
    ) -> Self {
        self.full_verdicts = true;
        self.capture = Some(capture);
        self
    }

    async fn apply_accept(&self, args: &EvalDecideToolArgs) -> ToolOutput {
        let card = match self.read_model.get_trigger_card(&args.trigger_id).await {
            Ok(Some(card)) => card,
            Ok(None) => return ToolOutput::error(format!("trigger {} not found", args.trigger_id)),
            Err(err) => return ToolOutput::error(err),
        };
        if card.thread_id.trim().is_empty() {
            return ToolOutput::error(format!(
                "trigger {} has no thread recorded; cannot accept without a thread to subscribe to",
                args.trigger_id
            ));
        }

        let slug = sanitize_slug(args.worktree_name.as_deref().unwrap_or_default());
        let scope = args
            .scope
            .clone()
            .unwrap_or_else(|| format!("rule:{}", args.matched_rules.join("+")));

        match self
            .coordinator
            .apply_assessed_accept(
                &args.trigger_id,
                &args.matched_rules,
                &scope,
                &slug,
            )
            .await
        {
            Ok(Some(ticket_id)) => {
                let mut decision = decision_json(args);
                decision["applied"] = json!(true);
                decision["ticket_id"] = json!(ticket_id);
                ToolOutput::ok(format!(
                    "Accepted trigger {}: ticket {ticket_id} created (worktree slug {slug:?}).",
                    args.trigger_id
                ))
                .with_structured(decision)
            }
            Ok(None) => ToolOutput::ok("Assessment observed or ignored under current rule modes; no ticket was created.")
                .with_structured(json!({"trigger_id":args.trigger_id, "applied":false, "decision":"observed_or_ignored"})),
            Err(err) => ToolOutput::error(format!("Failed to apply accept: {err}")),
        }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentEvalDecideTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_eval_decide",
            "Records the assessment verdict for one trigger: accept (requires a settled implementation direction, intent evidence, and a worktree name), explicit ignore (covers every enabled rule), stop, or unavailable. Exactly one verdict per enabled rule; matched_rules lists the enabled rules that matched.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" },
                    "decision": {
                        "type": "string",
                        "enum": ["accept", "ignore", "stop", "unavailable"]
                    },
                    "matched_rules": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "The enabled policy rules that matched; one entry per rule, no duplicates."
                    },
                    "direction": {
                        "type": "object",
                        "properties": {
                            "implementation_requested": { "type": "boolean" },
                            "target_basis": { "type": "string" },
                            "requires_design_decision": { "type": "boolean" },
                            "evidence": { "type": "string" }
                        }
                    },
                    "intent_evidence": { "type": "string" },
                    "scope": { "type": "string" },
                    "worktree_name": { "type": "string" },
                    "acknowledgement": { "type": "string" }
                    ,"policy_version": { "type": "string" }
                    ,"rule_verdicts": { "type": "array", "items": {"type":"object","properties":{"rule_id":{"type":"string"},"matched":{"type":"boolean"},"evidence":{"type":"string"}},"required":["rule_id","matched","evidence"],"additionalProperties":false} }
                },
                "required": ["trigger_id", "decision"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec![
            "orchestration".into(),
            "routing".into(),
            "assessment".into(),
        ];
        if self.full_verdicts {
            spec.input_schema["required"] = json!([
                "trigger_id",
                "decision",
                "policy_version",
                "rule_verdicts",
                "direction",
                "intent_evidence"
            ]);
            spec.input_schema["properties"]["direction"]["required"] = json!([
                "implementation_requested",
                "target_basis",
                "requires_design_decision",
                "evidence"
            ]);
        }
        if self.capture.is_some() {
            spec.risk = RiskLevel::ReadOnly;
            spec.timeout_ms = 5000;
        }
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<EvalDecideToolArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        let policy = match self.coordinator.repo().get_active_policy().await {
            Ok(policy) => policy.unwrap_or_default(),
            Err(error) => return ToolOutput::error(error),
        };
        let snapshot = if self.capture.is_some() {
            (*self.snapshot).clone()
        } else {
            crate::engine::eval::policy_snapshot_from_domain(&policy)
        };
        let valid = if self.full_verdicts {
            validate_full_rule_decision(&snapshot, &args)
        } else {
            validate_eval_decision(&snapshot.rules, &args)
        };
        if let Err(err) = valid {
            return ToolOutput::error(err);
        }
        if let Some(capture) = &self.capture {
            let mut captured = match capture.lock() {
                Ok(capture) => capture,
                Err(_) => return ToolOutput::error("assessment capture is unavailable"),
            };
            if captured.as_ref().is_some_and(|old| old != &args) {
                return ToolOutput::error(
                    "an assessment window may submit only one immutable verdict",
                );
            }
            *captured = Some(args.clone());
            return ToolOutput::ok("Validated assessment proposal captured; no ticket, stop, approval, or outside effect was applied.").with_structured(decision_json(&args));
        }

        match args.decision.as_str() {
            "accept" => self.apply_accept(&args).await,
            _ => {
                let application = match args.decision.as_str() {
                    "ignore" => {
                        "coordinator applies: records the decision (a would-accept audit while the matched rules are observe-only)"
                    }
                    "stop" => {
                        "coordinator applies: a person's stop withdraws the ticket's mandate"
                    }
                    _ => "coordinator applies: the trigger is re-queued for assessment",
                };
                let mut decision = decision_json(&args);
                decision["application"] = json!(application);
                ToolOutput::ok(format!(
                    "Decision recorded for trigger {}: {}.",
                    args.trigger_id, args.decision
                ))
                .with_structured(decision)
            }
        }
    }
}

pub struct SuperagentTicketRetryTool {
    repo: SuperagentRepository,
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentTicketRetryTool {
    pub fn new(repo: SuperagentRepository, coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self { repo, coordinator }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentTicketRetryTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_ticket_retry",
            "Retries a ticket's work by relaunching its worker assignment. Refused per the stage rules: ended tickets are never retried, a running worker is not retried, and a retry would not help a ticket waiting on a person.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" }
                },
                "required": ["ticket_id"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["orchestration".into(), "tickets".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<TicketIdArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.ticket_id.trim().is_empty() {
            return ToolOutput::error("ticket_id is required");
        }

        let ticket = match self.repo.get_ticket(&args.ticket_id).await {
            Ok(Some(ticket)) => ticket,
            Ok(None) => return ToolOutput::error(format!("ticket {} not found", args.ticket_id)),
            Err(err) => return ToolOutput::error(err),
        };
        let assignment = self
            .repo
            .get_active_assignment_for_ticket(&args.ticket_id)
            .await
            .unwrap_or(None);
        let mut view = ticket_view_from(&ticket, assignment.as_ref());
        view.approval_pending = match self.repo.get_pending_ticket_approval(&ticket.id).await {
            Ok(approval) => approval.is_some(),
            Err(error) => return ToolOutput::error(error),
        };

        if let Err(err) = refuse_ended(&ticket) {
            return ToolOutput::error(err);
        }
        if !can_retry(&view) {
            return ToolOutput::error(format!(
                "retry refused: ticket {} is at stage {} and can_retry says no (retry needs failed delivery, a failed/dropped report, or a human follow-up)",
                args.ticket_id,
                ticket_stage(&view)
            ));
        }

        match self.coordinator.launch_assignment(&args.ticket_id).await {
            Ok(assignment_id) => ToolOutput::ok(format!(
                "Ticket {} relaunched as assignment {assignment_id}",
                args.ticket_id
            )),
            Err(err) => ToolOutput::error(format!("Failed to relaunch ticket: {err}")),
        }
    }
}

pub struct SuperagentTicketStatusTool {
    repo: SuperagentRepository,
}

impl SuperagentTicketStatusTool {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentTicketStatusTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_ticket_status",
            "Reads the operational view of one ticket: its computed stage, whether it waits on a person, its terminal state, the open attention question, the latest worker report, and the assignment state.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" }
                },
                "required": ["ticket_id"]
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["orchestration".into(), "tickets".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<TicketIdArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.ticket_id.trim().is_empty() {
            return ToolOutput::error("ticket_id is required");
        }

        let ticket = match self.repo.get_ticket(&args.ticket_id).await {
            Ok(Some(ticket)) => ticket,
            Ok(None) => return ToolOutput::error(format!("ticket {} not found", args.ticket_id)),
            Err(err) => return ToolOutput::error(err),
        };
        let assignment = self
            .repo
            .get_active_assignment_for_ticket(&args.ticket_id)
            .await
            .unwrap_or(None);
        let mut view = ticket_view_from(&ticket, assignment.as_ref());
        view.approval_pending = match self.repo.get_pending_ticket_approval(&ticket.id).await {
            Ok(approval) => approval.is_some(),
            Err(error) => return ToolOutput::error(error),
        };
        let stage = ticket_stage(&view);

        ToolOutput::ok(format!("Ticket {} is at stage {}.", args.ticket_id, stage)).with_structured(
            json!({
                "ticket_id": ticket.id,
                "slug": ticket.short_slug,
                "title": ticket.title,
                "stage": stage.as_str(),
                "waiting_for_person": stage.is_waiting_for_person(),
                "holds_worker_slot": stage.holds_worker_slot(),
                "ended": ticket.ended_at.map(|_| json!({
                    "reason": ticket.end_reason,
                })),
                "attention_open": view.attention_open,
                "attention_question": ticket.active_attention.as_ref().map(|a| json!({
                    "question_id": a.question_id,
                    "prompt": a.prompt,
                    "options": a.options,
                })),
                "latest_report": ticket.latest_report.as_ref().map(|r| json!({
                    "state": report_state(r.status).to_string(),
                    "summary": r.summary,
                    "pull_request_url": r.pull_request_url,
                    "reported_at": r.reported_at.to_rfc3339(),
                })),
                "assignment": assignment.as_ref().map(|a| json!({
                    "id": a.id,
                    "status": format!("{:?}", a.status).to_lowercase(),
                })),
                "channels": ticket.channels.clone(),
            }),
        )
    }
}

pub struct SuperagentTicketNoteTool {
    repo: SuperagentRepository,
    outbox: OutboxQueue,
}

impl SuperagentTicketNoteTool {
    pub fn new(repo: SuperagentRepository) -> Self {
        let outbox = OutboxQueue::new(repo.clone());
        Self { repo, outbox }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentTicketNoteTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_ticket_note",
            "Attaches a bounded note (100 words max) to a ticket's conversation through the durable outbox.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["ticket_id", "text"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["orchestration".into(), "tickets".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<TicketNoteArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.ticket_id.trim().is_empty() {
            return ToolOutput::error("ticket_id is required");
        }
        if args.text.trim().is_empty() {
            return ToolOutput::error("text is required");
        }
        if let Err(err) = validate_word_budget(&args.text, NOTE_MAX_WORDS, "text") {
            return ToolOutput::error(err);
        }

        let ticket = match self.repo.get_ticket(&args.ticket_id).await {
            Ok(Some(ticket)) => ticket,
            Ok(None) => return ToolOutput::error(format!("ticket {} not found", args.ticket_id)),
            Err(err) => return ToolOutput::error(err),
        };
        let channel = match ticket.channels.first() {
            Some(channel) => channel.clone(),
            None => {
                return ToolOutput::error(format!(
                    "ticket {} has no channel to record the note on",
                    ticket.id
                ))
            }
        };

        match self
            .outbox
            .enqueue(
                Some(ticket.id.clone()),
                "superagent",
                &channel,
                json!({
                    "kind": "ticket_note",
                    "ticket_id": ticket.id,
                    "text": args.text,
                }),
            )
            .await
        {
            Ok(item_id) => ToolOutput::ok(format!(
                "Note recorded on ticket {} (outbox item {item_id}).",
                args.ticket_id
            )),
            Err(err) => ToolOutput::error(format!("Failed to record note: {err}")),
        }
    }
}

pub struct SuperagentTriggerRequeueTool {
    read_model: Arc<dyn EvalReadModel>,
    repo: SuperagentRepository,
}

impl SuperagentTriggerRequeueTool {
    pub fn new(read_model: Arc<dyn EvalReadModel>, repo: SuperagentRepository) -> Self {
        Self { read_model, repo }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentTriggerRequeueTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_trigger_requeue",
            "Requeues a trigger for assessment: validates the trigger exists and releases its thread's evaluation flag so intake can evaluate again.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "trigger_id": { "type": "string" }
                },
                "required": ["trigger_id"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["orchestration".into(), "routing".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<EvalToolArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if args.trigger_id.trim().is_empty() {
            return ToolOutput::error("trigger_id is required");
        }

        let card = match self.read_model.get_trigger_card(&args.trigger_id).await {
            Ok(Some(card)) => card,
            Ok(None) => return ToolOutput::error(format!("trigger {} not found", args.trigger_id)),
            Err(err) => return ToolOutput::error(err),
        };
        if card.thread_id.trim().is_empty() {
            return ToolOutput::error(format!(
                "trigger {} has no thread recorded; nothing to requeue",
                args.trigger_id
            ));
        }

        match self
            .repo
            .update_thread_eval_flag(&card.thread_id, false)
            .await
        {
            Ok(()) => ToolOutput::ok(format!(
                "Trigger {} requeued: thread {} released for evaluation.",
                args.trigger_id, card.thread_id
            )),
            Err(err) => ToolOutput::error(format!("Failed to requeue trigger: {err}")),
        }
    }
}

pub const REPLY_PURPOSES: &[&str] = &["answer", "result", "attention"];

pub fn validate_reply_purpose(purpose: &str) -> Result<(), String> {
    if REPLY_PURPOSES.contains(&purpose) {
        Ok(())
    } else {
        Err(format!(
            "purpose must be one of {} (got {purpose:?})",
            REPLY_PURPOSES.join("|")
        ))
    }
}

pub fn validate_reply_context(purpose: &str, ticket: &Ticket) -> Result<(), String> {
    if purpose == "attention" && ticket.active_attention.is_none() {
        return Err(
            "reply gate: purpose 'attention' requires an open attention question on the ticket"
                .into(),
        );
    }
    Ok(())
}

pub struct SuperagentReplyTool {
    repo: SuperagentRepository,
    outbox: Option<Arc<Outbox>>,
}

impl SuperagentReplyTool {
    pub fn new(repo: SuperagentRepository, outbox: Option<Arc<Outbox>>) -> Self {
        Self { repo, outbox }
    }
}

#[async_trait]
impl PhoenixTool for SuperagentReplyTool {
    fn plugin_id(&self) -> &str {
        "phoenix.superagent"
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "superagent_reply",
            "Sends a reply to a person on a ticket's thread. The reply gate applies: purpose is answer|result|attention, and 'attention' requires an open attention question on the target ticket.",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "ticket_id": { "type": "string" },
                    "trigger_id": { "type": "string" },
                    "purpose": {
                        "type": "string",
                        "enum": ["answer", "result", "attention"]
                    },
                    "text": { "type": "string" }
                },
                "required": ["purpose", "text"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["orchestration".into(), "replies".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let args = match parse_args::<ReplyArgs>(arguments) {
            Ok(args) => args,
            Err(err) => return ToolOutput::error(err),
        };
        if let Err(err) = validate_reply_purpose(&args.purpose) {
            return ToolOutput::error(err);
        }
        if args.text.trim().is_empty() {
            return ToolOutput::error("text is required");
        }
        if args.ticket_id.trim().is_empty() && args.trigger_id.trim().is_empty() {
            return ToolOutput::error("one of ticket_id or trigger_id is required");
        }

        let ticket = if !args.ticket_id.trim().is_empty() {
            match self.repo.get_ticket(&args.ticket_id).await {
                Ok(Some(ticket)) => ticket,
                Ok(None) => {
                    return ToolOutput::error(format!("ticket {} not found", args.ticket_id))
                }
                Err(err) => return ToolOutput::error(err),
            }
        } else {
            match resolve_unique_open_ticket_for_trigger(&self.repo, &args.trigger_id).await {
                Ok(ticket) => ticket,
                Err(err) => return ToolOutput::error(err),
            }
        };
        if let Err(err) = validate_reply_context(&args.purpose, &ticket) {
            return ToolOutput::error(err);
        }
        let destination = match ticket.channels.first() {
            Some(channel) => channel.clone(),
            None => {
                return ToolOutput::error(format!(
                    "ticket {} has no channel to reply on",
                    ticket.id
                ))
            }
        };

        match &self.outbox {
            Some(outbox) => {
                let draft = OutboxReceipt {
                    id: crate::ids::receipt_key(
                        "superagent",
                        "reply",
                        &crate::ids::key(&[
                            ticket.id.as_str(),
                            args.purpose.as_str(),
                            args.text.as_str(),
                        ]),
                    ),
                    ticket_id: ticket.id.clone(),
                    destination: destination.clone(),
                    purpose: args.purpose.clone(),
                    status: ReceiptStatus::Pending,
                    seq: Utc::now().timestamp_millis(),
                    attempts: 0,
                    drop_reason: None,
                };
                match outbox.send(&draft).await {
                    Ok(outcome) => ToolOutput::ok(format!(
                        "Reply recorded for ticket {} to {destination} (receipt {}, {}).",
                        ticket.id,
                        outcome.receipt.id,
                        if outcome.created {
                            "created"
                        } else {
                            "already existed (first writer wins)"
                        }
                    ))
                    .with_structured(json!({
                        "ticket_id": ticket.id,
                        "destination": destination,
                        "purpose": args.purpose,
                        "receipt_id": outcome.receipt.id,
                        "created": outcome.created,
                        "durable": true,
                    })),
                    Err(err) => ToolOutput::error(format!("Failed to record reply receipt: {err}")),
                }
            }
            None => {
                ToolOutput::ok(format!(
                    "Reply validated for ticket {} to {destination}; delivery handoff: wire a crate::receipts::Outbox handle at registration to make replies durable.",
                    ticket.id
                ))
                .with_structured(json!({
                    "ticket_id": ticket.id,
                    "destination": destination,
                    "purpose": args.purpose,
                    "text": args.text,
                    "durable": false,
                    "handoff": "register with Some(Arc<Outbox>) — Outbox::new(DurableStore::new(engine), Effects::new(store)) — after applying the durable spine DDL",
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{Attention, TicketDomain};
    use crate::domain::policy::{AdmissionStrength, Mandate as DomainMandate};
    use crate::policy::{AcceptMode, Rule};
    use serde_json::json;

    fn rule(id: &str, mode: AcceptMode, enabled: bool) -> Rule {
        Rule {
            id: id.into(),
            name: format!("Rule {id}"),
            instruction: format!("do the work of {id}"),
            enabled,
            mode,
        }
    }

    fn snapshot() -> PolicySnapshot {
        PolicySnapshot::seal(
            RuleSet {
                rules: vec![
                    rule("r1", AcceptMode::Auto, true),
                    rule("r2", AcceptMode::Observe, true),
                    rule("r3", AcceptMode::Off, true),
                    rule("r4", AcceptMode::Auto, false),
                ],
            },
            Vec::new(),
            false,
        )
    }

    fn mandate_fixture() -> DomainMandate {
        DomainMandate {
            policy_version: "test".into(),
            strength: AdmissionStrength::Explicit,
            authorized_scope: "test".into(),
            matched_rule_ids: Vec::new(),
            requester_id: "octocat".into(),
            source_id: "github".into(),
        }
    }

    fn ticket_fixture(id: &str) -> Ticket {
        Ticket {
            id: id.into(),
            short_slug: format!("slug-{id}"),
            title: format!("Ticket {id}"),
            domain_kind: TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate: mandate_fixture(),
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

    fn attention_fixture() -> Attention {
        Attention {
            question_id: "q1".into(),
            prompt: "Which fix do you prefer?".into(),
            options: vec!["a".into(), "b".into()],
            posed_at: Utc::now(),
        }
    }

    fn card_fixture() -> TriggerCard {
        TriggerCard {
            id: "trigger-1".into(),
            thread_id: "thread-1".into(),
            external_event_id: "evt-1".into(),
            actor: "octocat".into(),
            actor_name: "Octo Cat".into(),
            is_bot: false,
            addressed: true,
            text_preview: "CI is flaky again".into(),
            payload: json!({ "text": "CI is flaky again" }),
        }
    }

    fn decide_args(decision: &str, matched: &[&str]) -> EvalDecideToolArgs {
        EvalDecideToolArgs {
            trigger_id: "trigger-1".into(),
            decision: decision.into(),
            matched_rules: matched.iter().map(|r| (*r).to_string()).collect(),
            direction: DecideDirection {
                implementation_requested: true,
                target_basis: "addressed".into(),
                requires_design_decision: false,
                evidence: "the failing test is ours".into(),
            },
            intent_evidence: "sender asked for a fix".into(),
            scope: Some("repo scope".into()),
            worktree_name: Some("fix-ci-flake".into()),
            acknowledgement: None,
            policy_version: None,
            rule_verdicts: Vec::new(),
        }
    }

    #[test]
    fn accept_with_everything_settled_validates() {
        assert_eq!(
            validate_eval_decision(&snapshot().rules, &decide_args("accept", &["r1"])),
            Ok(())
        );
    }

    #[test]
    fn decision_must_be_from_the_vocabulary() {
        for decision in ["accept", "ignore", "stop", "unavailable"] {
            let mut args = decide_args(decision, &[]);
            if decision == "accept" {
                args.matched_rules = vec!["r1".into()];
            }
            assert!(
                validate_eval_decision(&snapshot().rules, &args).is_ok(),
                "{decision} is a valid decision"
            );
        }
        let args = decide_args("maybe", &[]);
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
    }

    #[test]
    fn matched_rules_must_be_enabled_unique_rules() {
        assert!(
            validate_eval_decision(&snapshot().rules, &decide_args("accept", &["nope"])).is_err()
        );
        assert!(
            validate_eval_decision(&snapshot().rules, &decide_args("accept", &["r4"])).is_err()
        );
        assert!(
            validate_eval_decision(&snapshot().rules, &decide_args("accept", &["r1", "r1"]))
                .is_err()
        );
        assert!(
            validate_eval_decision(&snapshot().rules, &decide_args("accept", &["r1", "r2"]))
                .is_ok()
        );
    }

    #[test]
    fn accept_requires_matched_rule_direction_intent_and_worktree() {
        let mut args = decide_args("accept", &[]);
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());

        args.direction.requires_design_decision = true;
        args.matched_rules = vec!["r1".into()];
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());

        args.direction.requires_design_decision = false;
        args.direction.implementation_requested = false;
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());

        args.direction.implementation_requested = true;
        args.direction.target_basis.clear();
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
        args.direction.target_basis = "addressed".into();
        args.direction.evidence.clear();
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
        args.direction.evidence = "the failing test is ours".into();

        args.intent_evidence.clear();
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
        args.intent_evidence = "sender asked for a fix".into();

        args.worktree_name = None;
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
        args.worktree_name = Some("   ".into());
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
        args.worktree_name = Some("fix-ci-flake".into());
        assert_eq!(validate_eval_decision(&snapshot().rules, &args), Ok(()));
    }

    #[test]
    fn explicit_ignore_needs_no_matched_rules() {
        let args = decide_args("ignore", &[]);
        assert_eq!(validate_eval_decision(&snapshot().rules, &args), Ok(()));
        let args = decide_args("ignore", &["r1"]);
        assert_eq!(validate_eval_decision(&snapshot().rules, &args), Ok(()));
    }

    #[test]
    fn missing_trigger_id_is_refused() {
        let mut args = decide_args("ignore", &[]);
        args.trigger_id = "  ".into();
        assert!(validate_eval_decision(&snapshot().rules, &args).is_err());
    }

    #[test]
    fn direction_settledness_follows_its_fields() {
        let settled = DecideDirection {
            implementation_requested: true,
            target_basis: "addressed".into(),
            requires_design_decision: false,
            evidence: "why".into(),
        };
        assert!(direction_is_settled(&settled));
        assert!(!direction_is_settled(&DecideDirection {
            implementation_requested: false,
            ..settled.clone()
        }));
        assert!(!direction_is_settled(&DecideDirection {
            requires_design_decision: true,
            ..settled.clone()
        }));
        assert!(!direction_is_settled(&DecideDirection {
            target_basis: "  ".into(),
            ..settled.clone()
        }));
        assert!(!direction_is_settled(&DecideDirection {
            evidence: String::new(),
            ..settled
        }));
    }

    #[test]
    fn word_and_char_budgets() {
        assert_eq!(word_count("one two  three\nfour"), 4);
        assert_eq!(word_count("   "), 0);
        assert!(validate_word_budget(&"word ".repeat(100), 100, "text").is_ok());
        assert!(validate_word_budget(&"word ".repeat(101), 100, "text").is_err());
        assert!(validate_char_budget(&"x".repeat(300), 300, "reason").is_ok());
        assert!(validate_char_budget(&"x".repeat(301), 300, "reason").is_err());
        let multibyte = "é".repeat(300);
        assert!(validate_char_budget(&multibyte, 300, "reason").is_ok());
    }

    #[test]
    fn slug_sanitization() {
        assert_eq!(sanitize_slug("Fix CI Flake!"), "fix-ci-flake");
        assert_eq!(sanitize_slug("  --weird__name--  "), "weird-name");
        assert_eq!(sanitize_slug(""), "task");
        let long: String = "a".repeat(100);
        assert_eq!(sanitize_slug(&long).len(), 48);
    }

    #[test]
    fn cursor_parsing_and_paging() {
        assert_eq!(parse_cursor(&None), Ok(None));
        assert_eq!(parse_cursor(&Some("3".into())), Ok(Some(3)));
        assert!(parse_cursor(&Some("-1".into())).is_err());
        assert!(parse_cursor(&Some("x".into())).is_err());

        let items: Vec<u32> = (0..7).collect();
        let (page, next) = page_slice(&items, None, 5);
        assert_eq!(page, vec![0, 1, 2, 3, 4]);
        assert_eq!(next.as_deref(), Some("5"));
        let (page, next) = page_slice(&items, parse_cursor(&Some("5".into())).unwrap(), 5);
        assert_eq!(page, vec![5, 6]);
        assert_eq!(next, None, "exhausted list reports next_cursor: null");
        let (page, next) = page_slice(&items, Some(100), 5);
        assert!(page.is_empty());
        assert_eq!(next, None);
    }

    #[test]
    fn text_preview_prefers_text_keys_and_truncates_on_char_boundary() {
        assert_eq!(
            text_preview_from_payload(&json!({ "text": "hello" })),
            "hello"
        );
        assert_eq!(
            text_preview_from_payload(&json!({ "body": "from body", "text": "from text" })),
            "from text",
            "the first present key in preference order wins"
        );
        assert_eq!(
            text_preview_from_payload(&json!({ "issue": { "number": 7 } })),
            json!({ "issue": { "number": 7 } }).to_string(),
            "no text key falls back to the compact JSON encoding"
        );
        let long = "é".repeat(TRIGGER_PREVIEW_CHARS + 10);
        let preview = text_preview_from_payload(&json!({ "text": long }));
        assert_eq!(preview.chars().count(), TRIGGER_PREVIEW_CHARS + 1);
        assert!(preview.ends_with('…'));
        assert!(preview.starts_with(&"é".repeat(TRIGGER_PREVIEW_CHARS)));
    }

    #[test]
    fn eval_context_renders_version_and_enabled_rules_only() {
        let snapshot = snapshot();
        let tickets = vec![ticket_fixture("t1"), ticket_fixture("t2")];
        let context = build_eval_context(&card_fixture(), &tickets, &snapshot);

        assert_eq!(context["trigger"]["id"], "trigger-1");
        assert_eq!(context["trigger"]["actor"], "octocat");
        assert_eq!(context["trigger"]["thread"], "thread-1");
        assert_eq!(context["policy"]["version"], snapshot.version.as_str());
        assert_eq!(context["policy"]["version"].as_str().unwrap().len(), 32);
        let rules = context["policy"]["enabled_rules"].as_array().unwrap();
        assert_eq!(
            rules
                .iter()
                .map(|r| r["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["r1", "r2", "r3"],
            "exactly the enabled rules receive verdicts (A3); r4 is disabled"
        );
        assert_eq!(context["thread_tickets"].as_array().unwrap().len(), 2);
        assert_eq!(context["thread_tickets_total"], 2);
        assert!(context["acceptance"]["note"]
            .as_str()
            .unwrap()
            .contains("prompt-side"));
        assert!(context["trigger"].get("payload").is_none());
    }

    #[test]
    fn ticket_view_projects_the_legacy_record() {
        let mut ticket = ticket_fixture("t1");
        let view = ticket_view_from(&ticket, None);
        assert!(view.ended.is_none());
        assert!(!view.delivery_failed);
        assert!(!view.attention_open);
        assert_eq!(view.assignment_state, None);

        ticket.stage = TicketStage::DeliveryFailed;
        assert!(ticket_view_from(&ticket, None).delivery_failed);

        ticket.stage = TicketStage::Queued;
        ticket.active_attention = Some(attention_fixture());
        let view = ticket_view_from(&ticket, None);
        assert!(view.attention_open);
        assert_eq!(ticket_stage(&view), crate::stage::Stage::PersonAnswer);

        let mut ticket = ticket_fixture("t1");
        ticket.latest_report = Some(crate::domain::model::AssignmentReport {
            status: ReportStatus::Working,
            summary: "on it".into(),
            pull_request_url: None,
            details: None,
            reported_at: Utc::now(),
        });
        assert_eq!(
            ticket_view_from(&ticket, None).latest_report,
            Some(ReportState::Progress)
        );

        let assignment = Assignment {
            id: "a1".into(),
            ticket_id: "t1".into(),
            worker_session_id: "worker-t1".into(),
            worker_role: "coder".into(),
            status: AssignmentStatus::Running,
            interrupted: false,
            started_at: Utc::now(),
            completed_at: None,
            latest_report: None,
        };
        assert_eq!(
            ticket_view_from(&ticket_fixture("t1"), Some(&assignment)).assignment_state,
            Some(AssignmentState::Running)
        );
    }

    #[test]
    fn ended_tickets_are_refused() {
        assert_eq!(refuse_ended(&ticket_fixture("t1")), Ok(()));

        let mut ended = ticket_fixture("t2");
        ended.ended_at = Some(Utc::now());
        ended.end_reason = Some("stopped by person".into());
        let err = refuse_ended(&ended).unwrap_err();
        assert!(err.contains("ended"), "refusal names the terminal state");
        assert!(err.contains("stopped by person"));

        let view = ticket_view_from(&ended, None);
        assert_eq!(ticket_stage(&view), crate::stage::Stage::Idle);
        assert!(!can_retry(&view));
    }

    #[test]
    fn retry_gates_follow_can_retry() {
        let mut ticket = ticket_fixture("t1");
        ticket.stage = TicketStage::DeliveryFailed;
        assert!(can_retry(&ticket_view_from(&ticket, None)));

        let assignment = Assignment {
            id: "a1".into(),
            ticket_id: "t1".into(),
            worker_session_id: "worker-t1".into(),
            worker_role: "coder".into(),
            status: AssignmentStatus::Running,
            interrupted: false,
            started_at: Utc::now(),
            completed_at: None,
            latest_report: None,
        };
        assert!(!can_retry(&ticket_view_from(
            &ticket_fixture("t1"),
            Some(&assignment)
        )));

        assert!(!can_retry(&ticket_view_from(&ticket_fixture("t1"), None)));
    }

    #[test]
    fn reply_purpose_and_context_gate() {
        for purpose in REPLY_PURPOSES {
            assert_eq!(validate_reply_purpose(purpose), Ok(()));
        }
        assert!(validate_reply_purpose("shout").is_err());

        let ticket = ticket_fixture("t1");
        assert!(validate_reply_context("attention", &ticket).is_err());
        assert_eq!(validate_reply_context("answer", &ticket), Ok(()));
        assert_eq!(validate_reply_context("result", &ticket), Ok(()));

        let mut with_question = ticket_fixture("t2");
        with_question.active_attention = Some(attention_fixture());
        assert_eq!(validate_reply_context("attention", &with_question), Ok(()));
    }

    #[test]
    fn eval_tool_specs_are_well_formed() {
        let read_model: Arc<dyn EvalReadModel> = Arc::new(FakeReadModel {
            card: None,
            tickets: Vec::new(),
        });
        let specs = vec![
            SuperagentEvalTool::new(read_model.clone(), Arc::new(snapshot())).spec(),
            SuperagentEvalReadTool::new(read_model).spec(),
        ];
        let names: Vec<&str> = specs.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(names, vec!["superagent_eval", "superagent_eval_read"]);
        for spec in &specs {
            assert!(!spec.description.is_empty());
            assert_eq!(spec.input_schema["type"], "object");
            assert_eq!(
                spec.input_schema["properties"]["trigger_id"]["type"],
                "string"
            );
        }
        let args = json!({"trigger_id": "t", "decision": "accept"});
        assert!(serde_json::from_value::<EvalDecideToolArgs>(args).is_ok());
        let args = json!({"trigger_id": null, "decision": "accept", "matched_rules": null, "direction": null});
        let parsed: EvalDecideToolArgs = serde_json::from_value(args).unwrap();
        assert!(parsed.trigger_id.is_empty());
        assert_eq!(parsed.decision, "accept");
        assert!(parsed.matched_rules.is_empty());
        assert!(!parsed.direction.implementation_requested);
    }

    struct FakeReadModel {
        card: Option<TriggerCard>,
        tickets: Vec<Ticket>,
    }

    #[async_trait]
    impl EvalReadModel for FakeReadModel {
        async fn get_trigger_card(&self, _trigger_id: &str) -> Result<Option<TriggerCard>, String> {
            Ok(self.card.clone())
        }

        async fn thread_tickets(&self, _thread_id: &str) -> Result<Vec<Ticket>, String> {
            Ok(self.tickets.clone())
        }
    }

    #[tokio::test]
    async fn eval_tool_errors_on_unknown_trigger() {
        let tool = SuperagentEvalTool::new(
            Arc::new(FakeReadModel {
                card: None,
                tickets: Vec::new(),
            }),
            Arc::new(snapshot()),
        );
        let out = tool.execute(&json!({ "trigger_id": "ghost" })).await;
        assert!(out.is_error);
        assert!(out.content.contains("not found"));

        let out = tool.execute(&json!({})).await;
        assert!(out.is_error);
        assert!(out.content.contains("trigger_id"));
    }

    #[tokio::test]
    async fn eval_tool_returns_context_with_policy_and_tickets() {
        let tool = SuperagentEvalTool::new(
            Arc::new(FakeReadModel {
                card: Some(card_fixture()),
                tickets: vec![ticket_fixture("t1")],
            }),
            Arc::new(snapshot()),
        );
        let out = tool.execute(&json!({ "trigger_id": "trigger-1" })).await;
        assert!(!out.is_error);
        let structured = out.structured.expect("structured context");
        assert_eq!(structured["trigger"]["id"], "trigger-1");
        assert_eq!(
            structured["policy"]["enabled_rules"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(structured["thread_tickets_total"], 1);
    }

    #[tokio::test]
    async fn eval_read_pages_tickets_and_reports_next_cursor() {
        let tickets: Vec<Ticket> = (0..7).map(|i| ticket_fixture(&format!("t{i}"))).collect();
        let tool = SuperagentEvalReadTool::new(Arc::new(FakeReadModel {
            card: Some(card_fixture()),
            tickets,
        }));

        let out = tool
            .execute(&json!({ "trigger_id": "trigger-1", "resource": "tickets" }))
            .await;
        assert!(!out.is_error);
        let structured = out.structured.expect("structured page");
        assert_eq!(structured["tickets"].as_array().unwrap().len(), 5);
        assert_eq!(structured["next_cursor"], json!("5"));

        let out = tool
            .execute(&json!({ "trigger_id": "trigger-1", "resource": "tickets", "cursor": "5" }))
            .await;
        let structured = out.structured.expect("structured final page");
        assert_eq!(structured["tickets"].as_array().unwrap().len(), 2);
        assert_eq!(structured["next_cursor"], json!(null), "done means null");

        let out = tool
            .execute(&json!({ "trigger_id": "trigger-1", "resource": "tickets", "cursor": "x" }))
            .await;
        assert!(out.is_error);
    }

    #[tokio::test]
    async fn eval_read_rejects_unknown_resource() {
        let tool = SuperagentEvalReadTool::new(Arc::new(FakeReadModel {
            card: Some(card_fixture()),
            tickets: Vec::new(),
        }));
        let out = tool
            .execute(&json!({ "trigger_id": "trigger-1", "resource": "secrets" }))
            .await;
        assert!(out.is_error);
        assert!(out.content.contains("trigger, tickets"));
    }
}
