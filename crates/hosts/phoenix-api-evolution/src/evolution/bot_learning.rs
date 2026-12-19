//! Bot-keyed learning routes over [`BotLearningLedger`].
//!
//! One route per state transition, all under `/api/bots/{bot_id}/...`:
//!
//! | Route | Transition |
//! |---|---|
//! | `POST /api/bots/{bot_id}/learning/proposals` | propose |
//! | `GET  /api/bots/{bot_id}/learning/proposals` | list that bot's proposals |
//! | `POST /api/bots/{bot_id}/learning/proposals/{proposal_id}/evaluate` | evaluate |
//! | `POST /api/bots/{bot_id}/learning/proposals/{proposal_id}/promote` | promote |
//! | `POST /api/bots/{bot_id}/learning/rollback` | rollback |
//! | `GET  /api/bots/{bot_id}/learning/timeline` | that bot's timeline |
//! | `GET  /api/bots/{bot_id}/learning/ledger` | that bot's whole partition |
//!
//! [`BotLearningLedger`] partitions proposals, revisions and active versions by
//! bot id; every lookup here carries the bot id the row was created under. Each
//! successful transition appends to the same bot's timeline (actor, time,
//! state, outcome), which is what the Learning tab renders. A refused
//! transition writes nothing and answers with a typed error: a failed evaluate
//! is an error status, never a silent 200.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use chrono::Utc;
use phoenix_learning::{
    BotLearningLedger, BotLedgerError, LearningProposal, LearningRevision, ProposalEvaluation,
    ProposalState,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;

/// Actor recorded when a request does not name one.
const DEFAULT_ACTOR: &str = "operator";

/// Default cap for the list, timeline and ledger reads.
const DEFAULT_LIMIT: usize = 200;

/// The process-wide bot learning partitions and their timelines.
///
/// The ledger keeps one partition per bot id; the hub adds the proposal
/// metadata and the transition timeline the routes need. Every state change
/// happens under one lock, so a transition and its timeline entry are written
/// together or not at all.
#[derive(Debug, Default)]
pub struct BotLearningHub {
    state: Mutex<HubState>,
}

#[derive(Debug, Default)]
struct HubState {
    ledger: BotLearningLedger,
    metadata: BTreeMap<String, BTreeMap<String, ProposalMetadata>>,
    timeline: BTreeMap<String, Vec<TimelineEvent>>,
}

#[derive(Debug, Clone, Default)]
struct ProposalMetadata {
    evidence: Option<String>,
    confidence: Option<f64>,
    salience: Option<f64>,
}

/// One entry of a bot's learning timeline, as the Learning tab renders it.
#[derive(Debug, Clone, Serialize)]
pub struct TimelineEvent {
    pub bot_id: String,
    pub actor: String,
    pub at: String,
    pub state: String,
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

impl TimelineEvent {
    fn new(bot_id: &str, actor: &str, state: &str, outcome: String) -> Self {
        Self {
            bot_id: bot_id.to_string(),
            actor: actor.to_string(),
            at: Utc::now().to_rfc3339(),
            state: state.to_string(),
            outcome,
            proposal_id: None,
            skill: None,
            revision: None,
        }
    }

    fn with_proposal(mut self, proposal_id: &str) -> Self {
        self.proposal_id = Some(proposal_id.to_string());
        self
    }

    fn with_skill(mut self, skill: &str) -> Self {
        self.skill = Some(skill.to_string());
        self
    }

    fn with_revision(mut self, revision: u64) -> Self {
        self.revision = Some(revision);
        self
    }
}

/// A proposal as the API answers it, including its route-level metadata.
#[derive(Debug, Clone, Serialize)]
pub struct ProposalView {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub body: String,
    pub state: ProposalState,
    pub evaluation: Option<EvaluationView>,
    pub evidence: Option<String>,
    pub confidence: Option<f64>,
    pub salience: Option<f64>,
}

/// The stored verdict of one evaluation.
#[derive(Debug, Clone, Serialize)]
pub struct EvaluationView {
    pub score: f64,
    pub passed: bool,
    pub reasons: String,
}

/// A revision as the API answers it.
#[derive(Debug, Clone, Serialize)]
pub struct RevisionView {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub version: u64,
    pub body: String,
    pub proposal_id: String,
    pub rolled_back_from: Option<u64>,
}

/// One bot's whole partition: rows, active versions and timeline.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerView {
    pub bot_id: String,
    pub proposals: Vec<ProposalView>,
    pub revisions: Vec<RevisionView>,
    pub active: BTreeMap<String, u64>,
    pub active_body: BTreeMap<String, String>,
    pub timeline: Vec<TimelineEvent>,
}

/// A propose request: a named skill pattern with its evidence and weights.
#[derive(Debug, Deserialize)]
pub struct ProposeRequest {
    pub name: String,
    pub body: String,
    #[serde(default)]
    pub evidence: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub salience: Option<f64>,
    #[serde(default)]
    pub actor: Option<String>,
}

/// An evaluate request: the verdict persisted on the proposal.
#[derive(Debug, Deserialize)]
pub struct EvaluateRequest {
    pub score: f64,
    pub passed: bool,
    #[serde(default)]
    pub reasons: String,
    #[serde(default)]
    pub actor: Option<String>,
}

/// A promote request.
#[derive(Debug, Deserialize)]
pub struct PromoteRequest {
    #[serde(default)]
    pub actor: Option<String>,
}

/// A rollback request naming the skill and the revision to restore.
#[derive(Debug, Deserialize)]
pub struct RollbackRequest {
    pub skill: String,
    pub revision: u64,
    #[serde(default)]
    pub actor: Option<String>,
}

/// Filters for the proposal list.
#[derive(Debug, Deserialize)]
pub struct ProposalQuery {
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Limits for the timeline read.
#[derive(Debug, Deserialize)]
pub struct TimelineQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Why a transition was refused.
#[derive(Debug, thiserror::Error)]
pub enum TransitionError {
    /// The ledger refused the transition.
    #[error(transparent)]
    Ledger(#[from] BotLedgerError),
    /// The request itself is malformed.
    #[error("{0}")]
    InvalidRequest(&'static str),
    /// The proposal is already promoted and cannot be evaluated again.
    #[error("proposal '{0}' was already promoted; propose a new revision instead")]
    AlreadyPromoted(String),
}

impl TransitionError {
    fn status(&self) -> StatusCode {
        match self {
            Self::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            Self::AlreadyPromoted(_) => StatusCode::CONFLICT,
            Self::Ledger(error) => match error {
                BotLedgerError::EmptyBotId
                | BotLedgerError::EmptySkill
                | BotLedgerError::EmptyBody => StatusCode::BAD_REQUEST,
                BotLedgerError::ProposalNotFound(_) => StatusCode::NOT_FOUND,
                BotLedgerError::NotEvaluated(_) => StatusCode::CONFLICT,
                BotLedgerError::RevisionNotFound { .. } => StatusCode::NOT_FOUND,
            },
        }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::AlreadyPromoted(_) => "already_promoted",
            Self::Ledger(error) => match error {
                BotLedgerError::EmptyBotId
                | BotLedgerError::EmptySkill
                | BotLedgerError::EmptyBody => "invalid_request",
                BotLedgerError::ProposalNotFound(_) => "proposal_not_found",
                BotLedgerError::NotEvaluated(_) => "not_evaluated",
                BotLedgerError::RevisionNotFound { .. } => "revision_not_found",
            },
        }
    }
}

impl IntoResponse for TransitionError {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = json!({"error": self.to_string(), "code": self.code()});
        (status, Json(body)).into_response()
    }
}

impl BotLearningHub {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a proposal in `bot_id`'s partition only.
    ///
    /// # Errors
    ///
    /// Fails when the bot id, name or body is blank, or a weight is not a
    /// finite number.
    pub async fn propose(
        &self,
        bot_id: &str,
        request: ProposeRequest,
    ) -> Result<ProposalView, TransitionError> {
        let ProposeRequest {
            name,
            body,
            evidence,
            confidence,
            salience,
            actor,
        } = request;
        if confidence.is_some_and(|value| !value.is_finite()) {
            return Err(TransitionError::InvalidRequest(
                "confidence must be a finite number",
            ));
        }
        if salience.is_some_and(|value| !value.is_finite()) {
            return Err(TransitionError::InvalidRequest(
                "salience must be a finite number",
            ));
        }
        let mut state = self.state.lock().await;
        let proposal = state.ledger.propose(bot_id, &name, &body)?;
        let bot = proposal.bot_id.clone();
        state.metadata.entry(bot.clone()).or_default().insert(
            proposal.id.clone(),
            ProposalMetadata {
                evidence,
                confidence,
                salience,
            },
        );
        state.record(
            TimelineEvent::new(
                &bot,
                actor.as_deref().unwrap_or(DEFAULT_ACTOR),
                "proposed",
                format!("proposal '{}' proposed '{}'", proposal.id, proposal.skill),
            )
            .with_proposal(&proposal.id)
            .with_skill(&proposal.skill),
        );
        Ok(state.proposal_view(&proposal))
    }

    /// Persists the verdict on `bot_id`'s proposal.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is not in this bot's partition, was already
    /// promoted, or the score is not a finite number.
    pub async fn evaluate(
        &self,
        bot_id: &str,
        proposal_id: &str,
        request: EvaluateRequest,
    ) -> Result<ProposalView, TransitionError> {
        let EvaluateRequest {
            score,
            passed,
            reasons,
            actor,
        } = request;
        if !score.is_finite() {
            return Err(TransitionError::InvalidRequest(
                "score must be a finite number",
            ));
        }
        let mut state = self.state.lock().await;
        if let Some(existing) = state.ledger.proposal(bot_id, proposal_id) {
            if existing.state == ProposalState::Promoted {
                return Err(TransitionError::AlreadyPromoted(proposal_id.to_string()));
            }
        }
        let evaluation = ProposalEvaluation {
            score,
            passed,
            notes: reasons,
        };
        let proposal = state.ledger.evaluate(bot_id, proposal_id, evaluation)?;
        let bot = proposal.bot_id.clone();
        let state_name = if proposal.state == ProposalState::Rejected {
            "rejected"
        } else {
            "evaluated"
        };
        let outcome = match &proposal.evaluation {
            Some(evaluation) => format!(
                "proposal '{}' {state_name} with score {}: {}",
                proposal.id, evaluation.score, evaluation.notes
            ),
            None => format!("proposal '{}' {state_name}", proposal.id),
        };
        state.record(
            TimelineEvent::new(&bot, actor.as_deref().unwrap_or(DEFAULT_ACTOR), state_name, outcome)
                .with_proposal(&proposal.id)
                .with_skill(&proposal.skill),
        );
        Ok(state.proposal_view(&proposal))
    }

    /// Promotes an evaluated proposal into a revision active for `bot_id` only.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is not in this bot's partition or has not
    /// passed evaluation.
    pub async fn promote(
        &self,
        bot_id: &str,
        proposal_id: &str,
        actor: Option<String>,
    ) -> Result<RevisionView, TransitionError> {
        let mut state = self.state.lock().await;
        let revision = state.ledger.promote(bot_id, proposal_id)?;
        let bot = revision.bot_id.clone();
        state.record(
            TimelineEvent::new(
                &bot,
                actor.as_deref().unwrap_or(DEFAULT_ACTOR),
                "promoted",
                format!("revision {} of '{}' is active", revision.version, revision.skill),
            )
            .with_proposal(proposal_id)
            .with_skill(&revision.skill)
            .with_revision(revision.version),
        );
        Ok(revision_view(&revision))
    }

    /// Rolls `bot_id`'s active revision for a skill back to the named revision.
    ///
    /// # Errors
    ///
    /// Fails when the revision is not one of this bot's revisions for the skill.
    pub async fn rollback(
        &self,
        bot_id: &str,
        request: RollbackRequest,
    ) -> Result<RevisionView, TransitionError> {
        let mut state = self.state.lock().await;
        let revision = state
            .ledger
            .rollback(bot_id, &request.skill, request.revision)?;
        let bot = revision.bot_id.clone();
        state.record(
            TimelineEvent::new(
                &bot,
                request.actor.as_deref().unwrap_or(DEFAULT_ACTOR),
                "rolled_back",
                format!(
                    "revision {} restored as revision {}",
                    request.revision, revision.version
                ),
            )
            .with_skill(&revision.skill)
            .with_revision(revision.version),
        );
        Ok(revision_view(&revision))
    }

    /// `bot_id`'s proposals, newest kept when `limit` is exceeded.
    pub async fn proposals(
        &self,
        bot_id: &str,
        state: Option<ProposalState>,
        limit: usize,
    ) -> Vec<ProposalView> {
        let guard = self.state.lock().await;
        let mut views = guard.proposals(bot_id.trim(), state);
        let start = views.len().saturating_sub(limit);
        views.split_off(start)
    }

    /// `bot_id`'s timeline, oldest first, capped to the most recent `limit`.
    pub async fn timeline(&self, bot_id: &str, limit: usize) -> Vec<TimelineEvent> {
        self.state
            .lock()
            .await
            .timeline_events(bot_id.trim(), limit)
    }

    /// `bot_id`'s whole partition.
    pub async fn ledger(&self, bot_id: &str) -> LedgerView {
        self.state.lock().await.ledger_view(bot_id.trim())
    }
}

impl HubState {
    fn record(&mut self, event: TimelineEvent) {
        self.timeline
            .entry(event.bot_id.clone())
            .or_default()
            .push(event);
    }

    fn proposal_view(&self, proposal: &LearningProposal) -> ProposalView {
        let metadata = self
            .metadata
            .get(&proposal.bot_id)
            .and_then(|bot| bot.get(&proposal.id))
            .cloned()
            .unwrap_or_default();
        ProposalView {
            id: proposal.id.clone(),
            bot_id: proposal.bot_id.clone(),
            name: proposal.skill.clone(),
            body: proposal.body.clone(),
            state: proposal.state,
            evaluation: proposal.evaluation.as_ref().map(|evaluation| EvaluationView {
                score: evaluation.score,
                passed: evaluation.passed,
                reasons: evaluation.notes.clone(),
            }),
            evidence: metadata.evidence,
            confidence: metadata.confidence,
            salience: metadata.salience,
        }
    }

    fn proposals(&self, bot_id: &str, state: Option<ProposalState>) -> Vec<ProposalView> {
        self.ledger
            .proposals(bot_id)
            .iter()
            .filter(|proposal| state.is_none_or(|wanted| proposal.state == wanted))
            .map(|proposal| self.proposal_view(proposal))
            .collect()
    }

    fn revisions(&self, bot_id: &str) -> Vec<RevisionView> {
        self.ledger
            .revisions(bot_id)
            .iter()
            .map(revision_view)
            .collect()
    }

    fn active(&self, bot_id: &str) -> (BTreeMap<String, u64>, BTreeMap<String, String>) {
        let skills: BTreeSet<&str> = self
            .ledger
            .revisions(bot_id)
            .iter()
            .map(|revision| revision.skill.as_str())
            .collect();
        let mut active = BTreeMap::new();
        let mut active_body = BTreeMap::new();
        for skill in skills {
            if let Some(version) = self.ledger.active_revision(bot_id, skill) {
                active.insert(skill.to_string(), version);
            }
            if let Some(body) = self.ledger.active_body(bot_id, skill) {
                active_body.insert(skill.to_string(), body.to_string());
            }
        }
        (active, active_body)
    }

    fn timeline_events(&self, bot_id: &str, limit: usize) -> Vec<TimelineEvent> {
        let events = self
            .timeline
            .get(bot_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let start = events.len().saturating_sub(limit);
        events.get(start..).map(|slice| slice.to_vec()).unwrap_or_default()
    }

    fn ledger_view(&self, bot_id: &str) -> LedgerView {
        let (active, active_body) = self.active(bot_id);
        LedgerView {
            bot_id: bot_id.to_string(),
            proposals: self.proposals(bot_id, None),
            revisions: self.revisions(bot_id),
            active,
            active_body,
            timeline: self.timeline_events(bot_id, usize::MAX),
        }
    }
}

fn revision_view(revision: &LearningRevision) -> RevisionView {
    RevisionView {
        id: revision.id.clone(),
        bot_id: revision.bot_id.clone(),
        name: revision.skill.clone(),
        version: revision.version,
        body: revision.body.clone(),
        proposal_id: revision.proposal_id.clone(),
        rolled_back_from: revision.rolled_back_from,
    }
}

fn parse_state(raw: &str) -> Option<ProposalState> {
    match raw.trim() {
        "pending" => Some(ProposalState::Pending),
        "evaluated" => Some(ProposalState::Evaluated),
        "rejected" => Some(ProposalState::Rejected),
        "promoted" => Some(ProposalState::Promoted),
        _ => None,
    }
}

/// The bot learning route family, sharing `hub` across every request.
pub fn routes<S>(hub: Arc<BotLearningHub>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/api/bots/{bot_id}/learning/proposals",
            get(list_proposals).post(propose),
        )
        .route(
            "/api/bots/{bot_id}/learning/proposals/{proposal_id}/evaluate",
            post(evaluate),
        )
        .route(
            "/api/bots/{bot_id}/learning/proposals/{proposal_id}/promote",
            post(promote),
        )
        .route("/api/bots/{bot_id}/learning/rollback", post(rollback))
        .route("/api/bots/{bot_id}/learning/timeline", get(timeline))
        .route("/api/bots/{bot_id}/learning/ledger", get(ledger))
        .layer(Extension(hub))
}

async fn propose(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path(bot_id): Path<String>,
    Json(request): Json<ProposeRequest>,
) -> Response {
    match hub.propose(&bot_id, request).await {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn list_proposals(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path(bot_id): Path<String>,
    Query(query): Query<ProposalQuery>,
) -> Response {
    let filter = match query.state.as_deref() {
        None => None,
        Some(raw) => match parse_state(raw) {
            Some(state) => Some(state),
            None => {
                return TransitionError::InvalidRequest(
                    "state must be one of pending, evaluated, rejected, promoted",
                )
                .into_response();
            }
        },
    };
    let proposals = hub
        .proposals(&bot_id, filter, query.limit.unwrap_or(DEFAULT_LIMIT))
        .await;
    Json(json!({
        "bot_id": bot_id.trim(),
        "proposals": proposals,
        "count": proposals.len(),
    }))
    .into_response()
}

async fn evaluate(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path((bot_id, proposal_id)): Path<(String, String)>,
    Json(request): Json<EvaluateRequest>,
) -> Response {
    match hub.evaluate(&bot_id, &proposal_id, request).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn promote(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path((bot_id, proposal_id)): Path<(String, String)>,
    Json(request): Json<PromoteRequest>,
) -> Response {
    match hub.promote(&bot_id, &proposal_id, request.actor).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn rollback(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path(bot_id): Path<String>,
    Json(request): Json<RollbackRequest>,
) -> Response {
    match hub.rollback(&bot_id, request).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn timeline(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path(bot_id): Path<String>,
    Query(query): Query<TimelineQuery>,
) -> Response {
    let events = hub
        .timeline(&bot_id, query.limit.unwrap_or(DEFAULT_LIMIT))
        .await;
    Json(json!({
        "bot_id": bot_id.trim(),
        "timeline": events,
        "count": events.len(),
    }))
    .into_response()
}

async fn ledger(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Path(bot_id): Path<String>,
) -> Response {
    Json(hub.ledger(&bot_id).await).into_response()
}
