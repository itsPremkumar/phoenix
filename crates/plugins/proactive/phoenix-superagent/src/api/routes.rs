//! HTTP Management REST Endpoints for Phoenix Superagent Web Panel.

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use axum::Router;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::domain::{cards::TicketCard, policy::AcceptMode, stage::TicketStage};
use crate::engine::coordinator::SuperagentCoordinator;
use crate::prompts::{PromptAssembler, PromptRole};
use crate::shadow::{promotion_readiness, RulePromotion};
use crate::storage::repository::{ApprovalRecord, ShadowAuditRecord};

/// Conservative A5 promotion defaults (plan §5.A A5: "thresholds are operator
/// config, defaults conservative") — at least 10 observations and 90%
/// would-accept precision against human overrides before a rule may flip to
/// `auto`. Overridable per request on `GET /promotion`.
pub const DEFAULT_MIN_OBSERVATIONS: u64 = 10;
pub const DEFAULT_MIN_PRECISION_PCT: u8 = 90;

/// The default page size of the `GET /shadow-audits` would-have-done feed.
pub const DEFAULT_SHADOW_AUDIT_PAGE: usize = 50;

/// Panel API error carrying the HTTP status it maps to. The A7 refusal
/// conventions (plan §5.A A7 + the file's `{"error": ...}` payload
/// convention): an unknown ticket is `404 Not Found`, a stage/decision-state
/// mismatch is `409 Conflict`, everything else is `500 Internal Server Error`.
/// The router renders the payload; the host's shared auth layer sits in front
/// of every route (this file owns no per-route auth).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelApiError {
    /// Unknown resource → `404`.
    NotFound(String),
    /// The resource is in the wrong state for the request (wrong stage,
    /// decision already recorded) → `409`.
    Conflict(String),
    /// Storage or internal failure → `500`.
    Internal(String),
}

impl std::fmt::Display for PanelApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(msg) | Self::Conflict(msg) | Self::Internal(msg) => f.write_str(msg),
        }
    }
}

impl From<String> for PanelApiError {
    fn from(err: String) -> Self {
        Self::Internal(err)
    }
}

/// Body of `POST /tickets/{id}/approval` (A7): the person's durable decision.
/// `approve` defaults to `false` — an absent verdict is a denial, never a
/// silent grant of authority.
#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalRequest {
    #[serde(default)]
    pub approve: bool,
    #[serde(default)]
    pub note: Option<String>,
}

/// Query of `GET /tickets` — filter by effective stage label
/// (`person/approval` for tickets awaiting a decision, otherwise the stored
/// stage's snake_case name).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TicketsQuery {
    #[serde(default)]
    pub stage: Option<String>,
}

/// Query of `GET /shadow-audits` — the paged would-have-done feed.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ShadowAuditsQuery {
    /// Cursor: the `evaluated_at` of the last row of the previous page.
    #[serde(default)]
    pub after: Option<String>,
    /// Page size (default [`DEFAULT_SHADOW_AUDIT_PAGE`]).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ShadowReviewRequest {
    #[serde(default)]
    pub agree: Option<bool>,
    #[serde(default)]
    pub accepted_later_by_human: Option<bool>,
    #[serde(default)]
    pub safety_relevant_miss: Option<bool>,
}

/// Query of `GET /promotion` — operator thresholds for the per-rule
/// promotion cards (plan A5 defaults when omitted).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PromotionQuery {
    #[serde(default)]
    pub min_observations: Option<u64>,
    #[serde(default)]
    pub min_precision_pct: Option<u8>,
}

#[derive(Serialize)]
pub struct OverviewResponse {
    pub needs_person: Vec<TicketCard>,
    pub active_worker_slots: usize,
    pub active_human_slots: usize,
    pub max_worker_slots: usize,
    pub total_open_tickets: usize,
}

#[derive(Serialize)]
pub struct ExecutionResponse {
    pub tickets: Vec<TicketCard>,
    pub active_slots: (usize, usize),
}

#[derive(Serialize)]
pub struct PromptsResponse {
    pub assembled_router_prompt: String,
    pub assembled_worker_prompt: String,
    pub custom_sections: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
pub struct UpdatePolicyRequest {
    pub accept_mode: AcceptMode,
    pub rules: Vec<crate::domain::policy::PolicyRule>,
    #[serde(default)]
    pub rule_modes: Option<std::collections::BTreeMap<String, AcceptMode>>,
}

pub struct SuperagentPanelApi {
    coordinator: Arc<SuperagentCoordinator>,
    assembler: PromptAssembler,
}

impl SuperagentPanelApi {
    pub fn scope(&self) -> &crate::engine::runtime::RuntimeScope {
        self.coordinator.repo().scope()
    }
    pub fn runtime_ready(&self) -> bool {
        self.coordinator.runtime_ready()
    }

    pub fn new(coordinator: Arc<SuperagentCoordinator>) -> Self {
        let assembler = coordinator.prompt_assembler();
        Self {
            coordinator,
            assembler,
        }
    }

    /// 1. Overview Tab: Items needing human action
    pub async fn get_overview(&self) -> Result<Value, String> {
        let open_tickets = self.coordinator.repo().list_open_tickets().await?;
        let (active_workers, active_humans) = self.coordinator.slots().active_count().await;

        let pending: std::collections::HashSet<_> = self
            .coordinator
            .repo()
            .list_pending_ticket_approvals()
            .await?
            .into_iter()
            .map(|a| a.ticket_id)
            .collect();
        let mut needs_person = Vec::new();
        for ticket in &open_tickets {
            if ticket.stage.is_waiting_for_person() || pending.contains(&ticket.id) {
                let mut card = TicketCard::from_ticket(ticket);
                if pending.contains(&ticket.id) {
                    card.stage_label = "person/approval";
                }
                needs_person.push(card);
            }
        }

        let resp = OverviewResponse {
            needs_person,
            active_worker_slots: active_workers,
            active_human_slots: active_humans,
            max_worker_slots: self.coordinator.slots().max_workers(),
            total_open_tickets: open_tickets.len(),
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 2. Execution Tab: All tickets, stages, and worktree slots
    pub async fn get_execution(&self) -> Result<Value, String> {
        let tickets = self.coordinator.repo().list_open_tickets().await?;
        let cards: Vec<TicketCard> = tickets.iter().map(TicketCard::from_ticket).collect();
        let slots = self.coordinator.slots().active_count().await;

        let resp = ExecutionResponse {
            tickets: cards,
            active_slots: slots,
        };

        Ok(serde_json::to_value(resp).unwrap_or_default())
    }

    /// 3. Eval Tab: Policy, Admission Matrix, and Active Rules
    pub async fn get_eval_policy(&self) -> Result<Value, String> {
        let policy = self
            .coordinator
            .repo()
            .get_active_policy()
            .await?
            .unwrap_or_default();
        Ok(serde_json::to_value(policy).unwrap_or_default())
    }

    pub async fn update_eval_policy(&self, req: UpdatePolicyRequest) -> Result<(), String> {
        let mut policy = self
            .coordinator
            .repo()
            .get_active_policy()
            .await?
            .unwrap_or_default();
        policy.accept_mode = req.accept_mode;
        policy.rules = req.rules;
        if let Some(modes) = req.rule_modes {
            if modes
                .keys()
                .any(|id| !policy.rules.iter().any(|rule| &rule.id == id))
            {
                return Err("rule_modes contains an unknown rule id".into());
            }
            policy.rule_modes = modes;
        }
        policy.version = format!("{}.{}.{}", 1, 0, chrono::Utc::now().timestamp());
        self.coordinator.repo().save_policy(&policy).await
    }

    /// 4. Prompts Tab: 8-Layer Assembled Prompts and 3-Way Diff
    pub async fn get_prompts(&self) -> Result<Value, String> {
        let policy = self.coordinator.repo().get_active_policy().await?;
        let router_prompt = self.assembler.assemble(
            PromptRole::Router,
            &std::collections::HashMap::new(),
            policy.as_ref(),
        );
        let worker_prompt = self.assembler.assemble(
            PromptRole::Worker,
            &std::collections::HashMap::new(),
            policy.as_ref(),
        );

        Ok(json!({
            "router_prompt": router_prompt,
            "worker_prompt": worker_prompt,
        }))
    }

    /// 5. Sources Tab: Configured Event Sources
    pub async fn get_sources(&self) -> Result<Value, String> {
        let sources = self.coordinator.repo().list_sources().await?;
        Ok(serde_json::to_value(sources).unwrap_or_default())
    }

    /// Action: Retry a blocked or failed ticket
    pub async fn retry_ticket(&self, ticket_id: &str) -> Result<(), String> {
        let ticket = self
            .coordinator
            .repo()
            .get_ticket(ticket_id)
            .await?
            .ok_or_else(|| "ticket not found".to_string())?;
        if !ticket.is_open()
            || ticket.active_attention.is_some()
            || self
                .coordinator
                .repo()
                .get_pending_ticket_approval(ticket_id)
                .await?
                .is_some()
        {
            return Err("ticket is ended or waiting on a person; retry refused".into());
        }
        match self
            .coordinator
            .resume_ticket(ticket_id, &ticket.mandate.source_id)
            .await?
        {
            crate::engine::coordinator::ResumeOutcome::Revoked { .. } => {
                return Err("mandate no longer authorizes a retry".into())
            }
            crate::engine::coordinator::ResumeOutcome::NotOpen => {
                return Err("ticket has ended".into())
            }
            _ => {}
        }
        Ok(())
    }

    /// Action: Abort/End a ticket
    pub async fn abort_ticket(&self, ticket_id: &str, reason: &str) -> Result<(), String> {
        self.coordinator.cancel_worker(ticket_id);
        self.coordinator
            .repo()
            .end_ticket_with_outcome(ticket_id, crate::stage::Outcome::Stopped, reason)
            .await?;
        self.coordinator.slots().release_slot(ticket_id).await;
        Ok(())
    }

    /// 6. Tickets Tab: open tickets with an optional effective-stage filter
    /// (`?stage=...`). The `person/approval` label (A7) selects tickets with
    /// a durable pending approval decision — the stage is derived from the
    /// pending approval row, never stored on the ticket; every other label is
    /// the ticket's stored stage's snake_case name (`queued`, `working`,
    /// `awaiting_review`, ...).
    pub async fn list_tickets(&self, query: TicketsQuery) -> Result<Value, PanelApiError> {
        let tickets = self
            .coordinator
            .repo()
            .list_open_tickets()
            .await
            .map_err(PanelApiError::Internal)?;
        let pending: std::collections::HashSet<String> = self
            .coordinator
            .repo()
            .list_pending_ticket_approvals()
            .await
            .map_err(PanelApiError::Internal)?
            .into_iter()
            .map(|approval| approval.ticket_id)
            .collect();

        let cards: Vec<TicketCard> = tickets
            .iter()
            .filter(|ticket| match query.stage.as_deref() {
                Some(stage) => effective_stage_label(ticket, &pending) == stage,
                None => true,
            })
            .map(|ticket| {
                let mut card = TicketCard::from_ticket(ticket);
                if pending.contains(&ticket.id) {
                    card.stage_label = "person/approval";
                }
                card
            })
            .collect();

        Ok(json!({
            "tickets": serde_json::to_value(cards).unwrap_or_default(),
            "total_open_tickets": tickets.len(),
            "stage": query.stage,
        }))
    }

    /// Action: record a person's approval decision on a ticket (A7). The
    /// ticket must be open and awaiting approval (`person/approval`): an
    /// unknown ticket is [`PanelApiError::NotFound`], a wrong-stage or ended
    /// ticket is [`PanelApiError::Conflict`]. Approve resolves the durable
    /// approval record, delivers the granted input to the worker through the
    /// coordinator's durable `delivery` path (the `capability.granted` fact
    /// rides the effect payload — the coordinator has no separate audit
    /// recorder, so the durable effect row plus the resolved approval record
    /// are the audit stream), and resumes the work. Deny ends the ticket
    /// `stopped` through the existing end path and frees its slot.
    pub async fn post_approval(
        &self,
        ticket_id: &str,
        req: ApprovalRequest,
    ) -> Result<Value, PanelApiError> {
        self.post_approval_as(ticket_id, req, "panel-operator")
            .await
    }

    /// The HTTP host supplies the approving actor; worker/source arguments are
    /// not an identity. The compatibility method above remains for trusted callers.
    pub async fn post_approval_as(
        &self,
        ticket_id: &str,
        req: ApprovalRequest,
        actor: &str,
    ) -> Result<Value, PanelApiError> {
        if actor.trim().is_empty() || actor.len() > 128 || actor.chars().any(char::is_control) {
            return Err(PanelApiError::Conflict(
                "invalid authenticated approval actor".into(),
            ));
        }
        if req
            .note
            .as_ref()
            .is_some_and(|note| note.chars().count() > 3_000)
        {
            return Err(PanelApiError::Conflict(
                "approval note exceeds 3000 characters".into(),
            ));
        }
        let ticket = self
            .coordinator
            .repo()
            .get_ticket(ticket_id)
            .await
            .map_err(PanelApiError::Internal)?
            .ok_or_else(|| PanelApiError::NotFound(format!("ticket {ticket_id} not found")))?;
        if !ticket.is_open() {
            return Err(PanelApiError::Conflict(format!(
                "ticket {ticket_id} has ended; no approval decision can change it"
            )));
        }
        let pending = self
            .coordinator
            .repo()
            .get_pending_ticket_approval(ticket_id)
            .await
            .map_err(PanelApiError::Internal)?
            .ok_or_else(|| {
                PanelApiError::Conflict(format!(
                    "ticket {ticket_id} is not awaiting an approval decision (not person/approval)"
                ))
            })?;

        let now = chrono::Utc::now().to_rfc3339();
        let record = ApprovalRecord {
            approved: req.approve,
            // The host-authenticated panel is the approving surface. A
            // worker's requested_by is NOT the identity of an approver.
            by: actor.into(),
            at: Some(now),
            note: req.note.clone(),
        };
        if !self
            .coordinator
            .repo()
            .try_resolve_ticket_approval(ticket_id, &record)
            .await
            .map_err(PanelApiError::Internal)?
        {
            return Err(PanelApiError::Conflict(
                "approval was concurrently resolved".into(),
            ));
        }

        if req.approve {
            // Approve: capability unlocked for this ticket only (plan A7).
            // The granted input reaches the worker as a durable delivery
            // effect keyed `capability.granted`.
            let note = req.note.clone().unwrap_or_default();
            let input = if note.is_empty() {
                "approved".to_string()
            } else {
                format!("approved: {note}")
            };
            self.coordinator
                .deliver_input(ticket_id, &input, "capability.granted")
                .await
                .map_err(PanelApiError::Internal)?;
            if self
                .coordinator
                .repo()
                .record_capability_event(
                    ticket_id,
                    "capability.granted",
                    phoenix_core::AuditActor::User,
                    &record.by,
                    &pending.requested_at,
                    phoenix_core::AuditOutcome::Succeeded,
                )
                .await
                .is_err()
            {
                tracing::warn!(%ticket_id, "canonical capability grant audit is unavailable");
            }
            Ok(json!({
                "status": "approved",
                "ticket_id": ticket_id,
                "capability": pending.capability,
            }))
        } else {
            // Deny: the ticket ends `stopped` with the person's reason (plan
            // A7), and the worker slot is freed.
            let reason = req
                .note
                .clone()
                .unwrap_or_else(|| "approval denied".to_string());
            self.coordinator
                .repo()
                .end_ticket_with_outcome(ticket_id, crate::stage::Outcome::Stopped, &reason)
                .await
                .map_err(PanelApiError::Internal)?;
            self.coordinator.slots().release_slot(ticket_id).await;
            Ok(json!({
                "status": "denied",
                "ticket_id": ticket_id,
                "end_reason": reason,
            }))
        }
    }

    /// 7. Shadow Audits Tab: the paged would-have-done feed (A5) — persisted
    /// observe-mode assessments, newest first.
    pub async fn get_shadow_audits(
        &self,
        query: ShadowAuditsQuery,
    ) -> Result<Value, PanelApiError> {
        let limit = query
            .limit
            .unwrap_or(DEFAULT_SHADOW_AUDIT_PAGE)
            .clamp(1, 500);
        let audits = self
            .coordinator
            .repo()
            .list_shadow_audits(query.after.as_deref(), limit)
            .await
            .map_err(PanelApiError::Internal)?;
        // The cursor for the next page is the last row's `evaluated_at` (only
        // meaningful when the page was full).
        let next_after = if audits.len() == limit {
            audits.last().map(|audit| audit.evaluated_at.clone())
        } else {
            None
        };
        Ok(json!({
            "audits": serde_json::to_value(&audits).unwrap_or_default(),
            "count": audits.len(),
            "next_after": next_after,
        }))
    }

    /// Human ground truth is recorded through the host-authenticated panel,
    /// never through a bot tool. Reviews change signals, not the prediction.
    pub async fn review_shadow_audit(
        &self,
        id: &str,
        request: ShadowReviewRequest,
    ) -> Result<Value, PanelApiError> {
        if request.agree.is_none()
            && request.accepted_later_by_human.is_none()
            && request.safety_relevant_miss.is_none()
        {
            return Err(PanelApiError::Conflict(
                "a human review signal is required".into(),
            ));
        }
        let mut audit = self
            .coordinator
            .repo()
            .get_shadow_audit(id)
            .await?
            .ok_or_else(|| PanelApiError::NotFound("shadow audit not found".into()))?;
        if let Some(agree) = request.agree {
            audit.precision_signals.human_overrode = Some(!agree);
        }
        if let Some(accepted) = request.accepted_later_by_human {
            audit.precision_signals.accepted_later_by_human = Some(accepted);
        }
        if let Some(missed) = request.safety_relevant_miss {
            audit.precision_signals.safety_relevant_miss = Some(missed);
        }
        self.coordinator
            .repo()
            .review_shadow_audit(id, &audit.precision_signals)
            .await?;
        // Feedback may update an advisory belief, never the policy itself.
        if self.coordinator.record_rule_feedback(&audit).await.is_err() {
            tracing::warn!("advisory rule belief update is unavailable");
        }
        Ok(json!({"id":id, "reviewed":true}))
    }

    /// 8. Promotion Tab: per-rule promotion cards (A5) computed from the
    /// persisted shadow audits — observations, human agreement/override
    /// counts, precision, and the [`promotion_readiness`] verdict under the
    /// operator's thresholds (plan defaults when omitted).
    pub async fn get_promotion(&self, query: PromotionQuery) -> Result<Value, PanelApiError> {
        let min_observations = query.min_observations.unwrap_or(DEFAULT_MIN_OBSERVATIONS);
        let min_precision_pct = query.min_precision_pct.unwrap_or(DEFAULT_MIN_PRECISION_PCT);
        // One page large enough for the aggregation; the feed endpoint is the
        // paged view.
        let audits = self
            .coordinator
            .repo()
            .list_shadow_audits(None, PROMOTION_AUDIT_SCAN_LIMIT)
            .await
            .map_err(PanelApiError::Internal)?;
        let policy = self
            .coordinator
            .repo()
            .get_active_policy()
            .await
            .map_err(PanelApiError::Internal)?
            .unwrap_or_default();
        let snapshot = crate::engine::eval::policy_snapshot_from_domain(&policy);
        let current_mode = match policy.accept_mode {
            AcceptMode::Off => crate::policy::AcceptMode::Off,
            AcceptMode::Observe => crate::policy::AcceptMode::Observe,
            AcceptMode::Auto => crate::policy::AcceptMode::Auto,
        };

        let mut rules: Vec<Value> = aggregate_rule_promotions(&audits, current_mode)
            .into_iter()
            .map(|mut card| {
                if let Some(rule) = snapshot.rules.find(&card.rule_id) {
                    card.current_mode = rule.mode;
                }
                let readiness = promotion_readiness(&card, min_observations, min_precision_pct);
                json!({
                    "rule_id": card.rule_id,
                    "observations": card.observations,
                    "would_accepts": card.would_accepts,
                    "human_agreements": card.human_agreements,
                    "human_overrides": card.human_overrides,
                    "current_mode": card.current_mode,
                    "safety_relevant_misses": card.safety_relevant_misses,
                    "precision_pct": card.precision_pct(),
                    "readiness": serde_json::to_value(readiness).unwrap_or_default(),
                })
            })
            .collect();
        rules.sort_by(|a, b| {
            a["rule_id"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["rule_id"].as_str().unwrap_or_default())
        });

        Ok(json!({
            "min_observations": min_observations,
            "min_precision_pct": min_precision_pct,
            "rules": rules,
            "suggestions": self.coordinator.rule_suggestions().await.unwrap_or_else(|_| json!([])),
            "suggestions_are_advisory": true,
        }))
    }
}

/// Scan bound for `GET /promotion`'s aggregation over persisted audits.
const PROMOTION_AUDIT_SCAN_LIMIT: usize = 10_000;

/// The ticket's effective stage label for the panel: `person/approval` (A7)
/// when a durable approval decision is pending on it, otherwise the stored
/// stage's snake_case name.
fn effective_stage_label(
    ticket: &crate::domain::model::Ticket,
    pending_approvals: &std::collections::HashSet<String>,
) -> String {
    if pending_approvals.contains(&ticket.id) {
        return "person/approval".to_string();
    }
    serde_json::to_value(ticket.stage)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Aggregate persisted shadow audits into per-rule promotion cards (A5).
///
/// A human verdict counts against precision when it contradicts the audit:
/// the person overrode a would-accept, or later performed themselves a work
/// item the assessment would have rejected. Agreement is the opposite:
/// a would-accept left as is (or performed later by a person), and nothing
/// else.
fn aggregate_rule_promotions(
    audits: &[ShadowAuditRecord],
    current_mode: crate::policy::AcceptMode,
) -> Vec<RulePromotion> {
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct Aggregates {
        observations: u64,
        would_accepts: u64,
        agreements: u64,
        overrides: u64,
        safety_misses: u64,
    }
    let mut by_rule: BTreeMap<String, Aggregates> = BTreeMap::new();
    for audit in audits {
        let entry = by_rule.entry(audit.rule_id.clone()).or_default();
        entry.observations += 1;
        if audit.would_accept {
            entry.would_accepts += 1;
        }
        let signals = audit.precision_signals;
        if signals.safety_relevant_miss == Some(true) {
            entry.safety_misses += 1;
        }
        if audit.would_accept {
            if signals.human_overrode == Some(true) {
                entry.overrides += 1;
            } else if signals.human_overrode == Some(false)
                || signals.accepted_later_by_human == Some(true)
            {
                entry.agreements += 1;
            }
        } else if signals.accepted_later_by_human == Some(true) {
            // The person performed the work the assessment would have
            // rejected: the not-accept was wrong.
            entry.overrides += 1;
        }
    }
    by_rule
        .into_iter()
        .map(|(rule_id, agg)| RulePromotion {
            rule_id,
            observations: agg.observations,
            would_accepts: agg.would_accepts,
            human_agreements: agg.agreements,
            human_overrides: agg.overrides,
            current_mode,
            safety_relevant_misses: agg.safety_misses,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// U3 Realtime: the panel's SSE ticket-state stream (plan §4 Play 2)
// ---------------------------------------------------------------------------

/// `GET /realtime/tickets` (full surface path
/// `/api/plugins/phoenix.superagent/v1/realtime/tickets`) — the panel's SSE
/// stream of compact ticket-state events (id / stage / title / attention —
/// exactly what [`crate::realtime::TicketEvent`] projects), pushed the
/// instant the ticket table changes. Replaces the panel's poll with LIVE
/// SELECT push; the poll stays as the host's fallback.
///
/// One LIVE SELECT subscription per client, scoped to the panel API's
/// workspace. A client disconnect drops the SSE body, which drops the
/// subscription and kills the live query (the SDK stream's `Drop`), so no
/// subscription outlives its connection. Auth follows the file's convention:
/// this file owns no per-route auth — the route inherits whatever guard the
/// surface it is merged into carries (the router's panel middleware when the
/// host wires one).
///
/// Merge this into the panel surface (the router wiring):
/// `create_router(api.clone()).merge(api::routes::realtime_router(api))` —
/// inside `create_router`, so the project-nested panels get their own
/// workspace-scoped stream and the panel middleware covers the stream.
pub fn realtime_router(api: Arc<SuperagentPanelApi>) -> Router {
    Router::new()
        .route("/realtime/tickets", get(get_realtime_tickets))
        .with_state(api)
}

/// The SSE handler. A subscription setup failure is `500` over the file's
/// `{"error": ...}` payload convention; everything after the handshake is the
/// stream itself.
async fn get_realtime_tickets(State(api): State<Arc<SuperagentPanelApi>>) -> Response {
    let workspace = api.scope().workspace.clone();
    let db = api.coordinator.engine().db().clone();
    match crate::realtime::ticket_event_stream(db, Some(workspace)).await {
        Ok(stream) => {
            let mut response = Sse::new(stream.map(crate::realtime::ticket_sse_event))
                .keep_alive(KeepAlive::default())
                .into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            response
                .headers_mut()
                .insert("x-accel-buffering", HeaderValue::from_static("no"));
            response
        }
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("realtime ticket subscription failed: {error}") })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::policy::{AdmissionStrength, Mandate};
    use crate::domain::stage::TicketStage;
    use crate::domain::{model::Ticket, model::TicketDomain};
    use crate::durable_store::DurableStore;
    use crate::effects::Effects;
    use crate::engine::coordinator::SuperagentCoordinator;
    use crate::engine::eval::EvalEngine;
    use crate::ids;
    use crate::receipts::Outbox;
    use crate::storage::SuperagentRepository;
    use axum::http::StatusCode;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::json;
    use std::collections::HashSet;

    /// In-memory panel over a coordinator with an attached spine (the
    /// activation shape), for panel-API tests.
    struct PanelFixture {
        repo: SuperagentRepository,
        coordinator: Arc<SuperagentCoordinator>,
        api: SuperagentPanelApi,
        effects: Effects,
    }

    async fn panel() -> PanelFixture {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine.clone());
        repo.initialize_schema().await.expect("superagent schema");
        let store = DurableStore::new(engine);
        store.apply_schema().await.expect("durable spine schema");
        let effects = Effects::new(store.clone());
        let outbox = Outbox::new(store, effects.clone());
        // The worktree paths are only exercised by accept_work, which these
        // panel flows do not run; the tempdirs may outlive the fixture.
        let work = tempfile::tempdir().expect("tempdir");
        let root = tempfile::tempdir().expect("tempdir");
        let coordinator = Arc::new(SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        ));
        coordinator
            .attach_spine(effects.clone(), outbox)
            .expect("attach spine");
        let api = SuperagentPanelApi::new(coordinator.clone());
        PanelFixture {
            repo,
            coordinator,
            api,
            effects,
        }
    }

    fn open_ticket(id: &str) -> Ticket {
        Ticket {
            id: id.to_string(),
            short_slug: format!("slug-{id}"),
            title: format!("Ticket {id}"),
            domain_kind: TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate: Mandate {
                policy_version: "test-v1".into(),
                strength: AdmissionStrength::Explicit,
                authorized_scope: "explicit_request".into(),
                matched_rule_ids: vec![],
                requester_id: "alice".into(),
                source_id: "github".into(),
            },
            origin_trigger_id: "trigger-1".into(),
            work_directory: format!("/tmp/work/{id}"),
            channels: vec!["thread-1".into()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    fn audit_with(
        decision: &str,
        rule: &str,
        at: &str,
        overrode: Option<bool>,
        accepted_later: Option<bool>,
    ) -> ShadowAuditRecord {
        ShadowAuditRecord {
            id: ids::key(&["shadow-audit", decision, rule]),
            decision_id: decision.into(),
            rule_id: rule.into(),
            would_accept: true,
            evaluated_at: at.into(),
            ticket_title: Some(format!("would-be ticket for {decision}")),
            scope_summary: Some(format!("rule:{rule}")),
            precision_signals: crate::shadow::PrecisionSignals {
                human_overrode: overrode,
                accepted_later_by_human: accepted_later,
                safety_relevant_miss: None,
            },
        }
    }

    fn stage_query(stage: &str) -> TicketsQuery {
        TicketsQuery {
            stage: Some(stage.to_string()),
        }
    }

    /// A7 approve: the pending request selects the ticket under the
    /// `person/approval` stage filter; the decision is durable, the granted
    /// input rides a `capability.granted` delivery effect, and the work
    /// resumes.
    #[tokio::test]
    async fn approval_route_approves_and_delivers_the_granted_input() {
        let panel = panel().await;
        panel
            .repo
            .create_ticket(&open_ticket("t-approve"))
            .await
            .expect("ticket");
        panel
            .coordinator
            .request_approval("t-approve", "worker", "scm.merge", "needs merge right")
            .await
            .expect("request approval");

        let body = panel
            .api
            .list_tickets(stage_query("person/approval"))
            .await
            .expect("list tickets");
        let selected: Vec<&str> = body["tickets"]
            .as_array()
            .expect("tickets array")
            .iter()
            .filter_map(|t| t["ticket_id"].as_str())
            .collect();
        assert_eq!(
            selected,
            vec!["t-approve"],
            "person/approval selects the pending ticket"
        );

        let body = panel
            .api
            .post_approval(
                "t-approve",
                ApprovalRequest {
                    approve: true,
                    note: Some("lgtm".into()),
                },
            )
            .await
            .expect("approve");
        assert_eq!(body["status"], json!("approved"));

        // The durable decision: pending cleared, record resolved with the
        // person's note.
        assert!(panel
            .repo
            .get_pending_ticket_approval("t-approve")
            .await
            .expect("pending")
            .is_none());
        let record = panel
            .repo
            .get_ticket_approval("t-approve")
            .await
            .expect("read")
            .expect("approval row");
        assert!(record.resolved);
        let decision = record.approval.expect("decision recorded");
        assert!(decision.approved);
        assert_eq!(decision.note.as_deref(), Some("lgtm"));

        // The granted input rides the durable delivery effect keyed
        // `capability.granted` (the coordinator has no separate audit
        // recorder; the effect row is the durable fact).
        let key = ids::effect_key("delivery", "t-approve:capability.granted");
        let row = panel
            .effects
            .store()
            .get_effect(&key)
            .await
            .expect("read effect")
            .expect("delivery effect stored");
        assert_eq!(row.kind, "delivery");
        assert_eq!(row.payload["event"], json!("capability.granted"));
        assert_eq!(row.payload["input"], json!("approved: lgtm"));

        // The work resumed with the granted input.
        assert!(panel
            .repo
            .get_active_assignment_for_ticket("t-approve")
            .await
            .expect("lookup")
            .is_some());
    }

    /// A7 deny: the ticket ends `stopped` with the person's reason and no
    /// capability is granted.
    #[tokio::test]
    async fn approval_route_deny_ends_the_ticket_stopped() {
        let panel = panel().await;
        panel
            .repo
            .create_ticket(&open_ticket("t-deny"))
            .await
            .expect("ticket");
        panel
            .coordinator
            .request_approval("t-deny", "worker", "deploy.prod", "deploy to production")
            .await
            .expect("request approval");

        let body = panel
            .api
            .post_approval(
                "t-deny",
                ApprovalRequest {
                    approve: false,
                    note: Some("too risky".into()),
                },
            )
            .await
            .expect("deny");
        assert_eq!(body["status"], json!("denied"));

        let ticket = panel
            .repo
            .get_ticket("t-deny")
            .await
            .expect("get")
            .expect("exists");
        assert!(ticket.ended_at.is_some(), "deny ends the ticket");
        assert_eq!(ticket.end_reason.as_deref(), Some("too risky"));
        assert!(panel
            .repo
            .get_pending_ticket_approval("t-deny")
            .await
            .expect("pending")
            .is_none());
        let record = panel
            .repo
            .get_ticket_approval("t-deny")
            .await
            .expect("read")
            .expect("approval row");
        assert!(record.resolved);
        assert!(!record.approval.as_ref().expect("decision").approved);

        // No capability was granted: no delivery effect exists.
        let key = ids::effect_key("delivery", "t-deny:capability.granted");
        assert!(
            panel
                .effects
                .store()
                .get_effect(&key)
                .await
                .expect("read effect")
                .is_none(),
            "a denial grants nothing"
        );
    }

    /// A7 refusals: unknown ticket → NotFound; an open ticket without a
    /// pending request → Conflict (wrong stage); an ended ticket → Conflict.
    #[tokio::test]
    async fn approval_route_refuses_unknown_and_wrong_stage() {
        let panel = panel().await;

        // Unknown ticket.
        let err = panel
            .api
            .post_approval(
                "ghost",
                ApprovalRequest {
                    approve: true,
                    note: None,
                },
            )
            .await
            .expect_err("unknown ticket is refused");
        assert!(
            matches!(err, PanelApiError::NotFound(ref msg) if msg.contains("ghost")),
            "unknown ticket → NotFound, got {err}"
        );

        // Open ticket without a pending request (wrong stage).
        panel
            .repo
            .create_ticket(&open_ticket("t-open"))
            .await
            .expect("ticket");
        let err = panel
            .api
            .post_approval(
                "t-open",
                ApprovalRequest {
                    approve: true,
                    note: None,
                },
            )
            .await
            .expect_err("wrong-stage ticket is refused");
        assert!(
            matches!(err, PanelApiError::Conflict(ref msg) if msg.contains("not awaiting an approval decision")),
            "wrong stage → Conflict, got {err}"
        );

        // Ended ticket, even with a pending request.
        panel
            .repo
            .create_ticket(&open_ticket("t-ended"))
            .await
            .expect("ticket");
        panel
            .coordinator
            .request_approval("t-ended", "worker", "scm.merge", "needs merge")
            .await
            .expect("request approval");
        panel
            .repo
            .end_ticket("t-ended", "superseded")
            .await
            .expect("end ticket");
        let err = panel
            .api
            .post_approval(
                "t-ended",
                ApprovalRequest {
                    approve: true,
                    note: None,
                },
            )
            .await
            .expect_err("ended ticket is refused");
        assert!(
            matches!(err, PanelApiError::Conflict(ref msg) if msg.contains("ended")),
            "ended ticket → Conflict, got {err}"
        );
    }

    /// The A5 feed: newest-first pages with an exclusive cursor, served by
    /// the shadow-audits endpoint.
    #[tokio::test]
    async fn shadow_audits_route_serves_the_paged_feed() {
        let panel = panel().await;
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-1",
                "triage",
                "2026-01-01T00:00:00+00:00",
                None,
                None,
            ))
            .await
            .expect("audit 1");
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-2",
                "triage",
                "2026-01-02T00:00:00+00:00",
                None,
                None,
            ))
            .await
            .expect("audit 2");
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-3",
                "deploy",
                "2026-01-03T00:00:00+00:00",
                None,
                None,
            ))
            .await
            .expect("audit 3");

        let body = panel
            .api
            .get_shadow_audits(ShadowAuditsQuery {
                after: None,
                limit: Some(2),
            })
            .await
            .expect("feed");
        assert_eq!(body["count"], json!(2));
        let decisions: Vec<&str> = body["audits"]
            .as_array()
            .expect("audits")
            .iter()
            .filter_map(|a| a["decision_id"].as_str())
            .collect();
        assert_eq!(decisions, vec!["dec-3", "dec-2"], "newest first");
        assert_eq!(
            body["next_after"],
            json!("2026-01-02T00:00:00+00:00"),
            "the cursor is the last row of the page"
        );

        let body = panel
            .api
            .get_shadow_audits(ShadowAuditsQuery {
                after: Some("2026-01-02T00:00:00+00:00".into()),
                limit: None,
            })
            .await
            .expect("second page");
        let decisions: Vec<&str> = body["audits"]
            .as_array()
            .expect("audits")
            .iter()
            .filter_map(|a| a["decision_id"].as_str())
            .collect();
        assert_eq!(decisions, vec!["dec-1"], "the cursor is exclusive");
    }

    /// The A5 promotion card: per-rule aggregates computed from the
    /// persisted audits under the operator's thresholds (and the plan
    /// defaults).
    #[tokio::test]
    async fn promotion_route_aggregates_persisted_audits() {
        let panel = panel().await;
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-1",
                "triage",
                "2026-01-01T00:00:00+00:00",
                Some(false),
                None,
            ))
            .await
            .expect("agreement audit");
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-2",
                "triage",
                "2026-01-02T00:00:00+00:00",
                None,
                None,
            ))
            .await
            .expect("unreviewed audit");
        panel
            .repo
            .save_shadow_audit(&audit_with(
                "dec-3",
                "deploy",
                "2026-01-03T00:00:00+00:00",
                Some(true),
                None,
            ))
            .await
            .expect("override audit");

        let body = panel
            .api
            .get_promotion(PromotionQuery {
                min_observations: Some(1),
                min_precision_pct: Some(50),
            })
            .await
            .expect("promotion");
        assert_eq!(body["min_observations"], json!(1));
        assert_eq!(body["min_precision_pct"], json!(50));
        let rules = body["rules"].as_array().expect("rules");
        let triage = rules
            .iter()
            .find(|r| r["rule_id"] == json!("triage"))
            .expect("triage card");
        assert_eq!(triage["observations"], json!(2));
        assert_eq!(triage["would_accepts"], json!(2));
        assert_eq!(triage["human_agreements"], json!(1));
        assert_eq!(triage["human_overrides"], json!(0));
        assert_eq!(triage["precision_pct"], json!(100));
        assert_eq!(triage["readiness"], json!("ready"));
        assert_eq!(triage["current_mode"], json!("observe"));

        let deploy = rules
            .iter()
            .find(|r| r["rule_id"] == json!("deploy"))
            .expect("deploy card");
        assert_eq!(deploy["observations"], json!(1));
        assert_eq!(deploy["human_overrides"], json!(1));
        assert_eq!(deploy["precision_pct"], json!(0));
        assert_eq!(deploy["readiness"], json!("below_precision"));

        // The plan defaults (conservative) apply without query params: two
        // observations are far below the default minimum.
        let body = panel
            .api
            .get_promotion(PromotionQuery::default())
            .await
            .expect("promotion defaults");
        assert_eq!(
            body["min_observations"],
            json!(DEFAULT_MIN_OBSERVATIONS),
            "the plan default threshold applies"
        );
        let rules = body["rules"].as_array().expect("rules");
        assert!(rules
            .iter()
            .all(|r| r["readiness"] == json!("insufficient_data")));
    }

    /// The refusal conventions of the A7 endpoints map onto their HTTP
    /// statuses over the file's `{"error": ...}` payload convention: unknown
    /// ticket → 404, wrong stage/state → 409, internal → 500. (The router's
    /// handlers render exactly this mapping.)
    #[tokio::test]
    async fn refusal_errors_map_to_404_409_and_500() {
        for (err, expected) in [
            (
                PanelApiError::NotFound("ticket ghost not found".into()),
                StatusCode::NOT_FOUND,
            ),
            (
                PanelApiError::Conflict("not awaiting an approval decision".into()),
                StatusCode::CONFLICT,
            ),
            (
                PanelApiError::Internal("storage down".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ] {
            let response = crate::router::render_panel_error(err).await;
            assert_eq!(response.status(), expected);
        }
    }

    /// The SSE endpoint hands back a `text/event-stream` response over the
    /// panel's engine (U3 Play 2) — tested without HTTP by calling the
    /// handler directly. Dropping the response (what a client disconnect does
    /// to it) drops the stream and kills the live query behind it.
    #[tokio::test]
    async fn realtime_tickets_route_opens_an_sse_stream() {
        let panel = panel().await;
        let api = Arc::new(panel.api);
        let response = get_realtime_tickets(State(api)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/event-stream"),
            "the panel stream is SSE"
        );
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-cache"),
        );
    }

    /// The effective-stage label: a pending approval selects
    /// `person/approval`; otherwise the stored stage's snake_case name.
    #[test]
    fn effective_stage_label_prefers_the_pending_approval() {
        let ticket = open_ticket("t-label");
        let mut pending = HashSet::new();
        pending.insert("t-label".to_string());
        assert_eq!(effective_stage_label(&ticket, &pending), "person/approval");
        assert_eq!(
            effective_stage_label(&ticket, &HashSet::new()),
            "queued",
            "the stored stage's serde name"
        );
    }
}
