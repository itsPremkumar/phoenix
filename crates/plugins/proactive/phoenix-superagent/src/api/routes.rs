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

pub const DEFAULT_MIN_OBSERVATIONS: u64 = 10;
pub const DEFAULT_MIN_PRECISION_PCT: u8 = 90;

pub const DEFAULT_SHADOW_AUDIT_PAGE: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelApiError {
    NotFound(String),
    Conflict(String),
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

#[derive(Debug, Clone, Deserialize)]
pub struct ApprovalRequest {
    #[serde(default)]
    pub approve: bool,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TicketsQuery {
    #[serde(default)]
    pub stage: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ShadowAuditsQuery {
    #[serde(default)]
    pub after: Option<String>,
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

    pub async fn get_sources(&self) -> Result<Value, String> {
        let sources = self.coordinator.repo().list_sources().await?;
        Ok(serde_json::to_value(sources).unwrap_or_default())
    }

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

    pub async fn abort_ticket(&self, ticket_id: &str, reason: &str) -> Result<(), String> {
        self.coordinator.cancel_worker(ticket_id);
        self.coordinator
            .repo()
            .end_ticket_with_outcome(ticket_id, crate::stage::Outcome::Stopped, reason)
            .await?;
        self.coordinator.slots().release_slot(ticket_id).await;
        Ok(())
    }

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

    pub async fn post_approval(
        &self,
        ticket_id: &str,
        req: ApprovalRequest,
    ) -> Result<Value, PanelApiError> {
        self.post_approval_as(ticket_id, req, "panel-operator")
            .await
    }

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
        if self.coordinator.record_rule_feedback(&audit).await.is_err() {
            tracing::warn!("advisory rule belief update is unavailable");
        }
        Ok(json!({"id":id, "reviewed":true}))
    }

    pub async fn get_promotion(&self, query: PromotionQuery) -> Result<Value, PanelApiError> {
        let min_observations = query.min_observations.unwrap_or(DEFAULT_MIN_OBSERVATIONS);
        let min_precision_pct = query.min_precision_pct.unwrap_or(DEFAULT_MIN_PRECISION_PCT);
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

const PROMOTION_AUDIT_SCAN_LIMIT: usize = 10_000;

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

pub fn realtime_router(api: Arc<SuperagentPanelApi>) -> Router {
    Router::new()
        .route("/realtime/tickets", get(get_realtime_tickets))
        .with_state(api)
}

async fn get_realtime_tickets(State(api): State<Arc<SuperagentPanelApi>>) -> Response {
    let workspace = api.scope().workspace.clone();
    let hubs = api.coordinator.realtime_hubs();
    match crate::realtime::ticket_event_stream(&hubs, Some(workspace)).await {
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

    struct PanelFixture {
        repo: SuperagentRepository,
        coordinator: Arc<SuperagentCoordinator>,
        api: SuperagentPanelApi,
        effects: Effects,
    }

    async fn panel() -> PanelFixture {
        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine.clone());
        repo.initialize_schema().await.expect("superagent schema");
        let store = DurableStore::new(engine);
        store.apply_schema().await.expect("durable spine schema");
        let effects = Effects::new(store.clone());
        let outbox = Outbox::new(store, effects.clone());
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

        assert!(panel
            .repo
            .get_active_assignment_for_ticket("t-approve")
            .await
            .expect("lookup")
            .is_some());
    }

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

    #[tokio::test]
    async fn approval_route_refuses_unknown_and_wrong_stage() {
        let panel = panel().await;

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
            "unknown ticket â†’ NotFound, got {err}"
        );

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
            "wrong stage â†’ Conflict, got {err}"
        );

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
            "ended ticket â†’ Conflict, got {err}"
        );
    }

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
