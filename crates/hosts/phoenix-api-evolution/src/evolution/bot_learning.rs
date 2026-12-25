//! Bot-keyed learning routes over the persistent [`BotLearningHub`].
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
//! Every proposal, revision, active revision and timeline entry lives in the
//! [`BotLearningRepository`], partitioned by authenticated owner and bot id.
//! Every request is scoped from its principal before lookup or mutation, so a
//! user never sees another owner's rows. Each successful transition appends
//! the authenticated principal as actor to the same bot's timeline (time,
//! state, outcome), which is what the Learning tab renders. A refused
//! transition writes nothing and answers with a typed error: a failed evaluate
//! is an error status, never a silent 200.
//!
//! The domain types are [`phoenix_learning`]'s proposal/revision rows; the
//! storage contract and the timeline entry are the bot plugin's
//! ([`phoenix_bot::learning`]).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use phoenix_bot::learning::{BotLearningRepository, StoredProposal};
use phoenix_learning::{
    BotLedgerError, LearningProposal, LearningRevision, ProposalEvaluation, ProposalState,
};
use phoenix_security::identity::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;

pub use phoenix_bot::learning::TimelineEvent;

/// Actor recorded when a request does not name one.
const DEFAULT_ACTOR: &str = "operator";

/// Default cap for the list, timeline and ledger reads.
const DEFAULT_LIMIT: usize = 200;

/// The bot learning hub: routes and transitions over the durable ledger.
///
/// All ledger state lives in the [`BotLearningRepository`]. The hub holds the
/// store handle and one lock that serializes this process's
/// read-transition-write sequences - the lock guards an operation, not any
/// state - while the store's unique indexes guard the same rows across
/// processes.
pub struct BotLearningHub {
    repository: Arc<dyn BotLearningRepository>,
    transitions: Arc<Mutex<()>>,
}

impl fmt::Debug for BotLearningHub {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BotLearningHub")
            .finish_non_exhaustive()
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
pub struct BotLearningRollbackRequest {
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
    /// The durable ledger could not be read or written.
    #[error("the learning ledger is unavailable: {0}")]
    Storage(String),
}

impl TransitionError {
    fn status(&self) -> StatusCode {
        match self {
            Self::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            Self::AlreadyPromoted(_) => StatusCode::CONFLICT,
            Self::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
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
            Self::Storage(_) => "storage_error",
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
    /// A hub over one durable ledger repository.
    #[must_use]
    pub fn new(repository: Arc<dyn BotLearningRepository>) -> Self {
        Self {
            repository,
            transitions: Arc::new(Mutex::new(())),
        }
    }

    fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repository: self.repository.scoped_to(owner_id),
            transitions: self.transitions.clone(),
        }
    }

    /// Records a proposal in `bot_id`'s partition only.
    ///
    /// # Errors
    ///
    /// Fails when the bot id, name or body is blank, a weight is not a finite
    /// number, or the ledger cannot be written.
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
        let bot_id = bot_key(bot_id)?;
        if name.trim().is_empty() {
            return Err(BotLedgerError::EmptySkill.into());
        }
        if body.trim().is_empty() {
            return Err(BotLedgerError::EmptyBody.into());
        }
        let _guard = self.transitions.lock().await;
        let proposals = self.list_proposals(bot_id).await?;
        let proposal = LearningProposal {
            id: next_proposal_id(&proposals),
            bot_id: bot_id.to_string(),
            skill: name,
            body,
            state: ProposalState::Pending,
            evaluation: None,
        };
        let stored = StoredProposal {
            proposal,
            evidence,
            confidence,
            salience,
        };
        let event = TimelineEvent::new(
            &stored.proposal.bot_id,
            actor.as_deref().unwrap_or(DEFAULT_ACTOR),
            "proposed",
            format!(
                "proposal '{}' proposed '{}'",
                stored.proposal.id, stored.proposal.skill
            ),
        )
        .with_proposal(&stored.proposal.id)
        .with_skill(&stored.proposal.skill);
        // One write: the proposal row and its timeline entry commit together.
        self.repository
            .commit_proposal(&stored, event)
            .await
            .map_err(TransitionError::Storage)?;
        Ok(proposal_view(&stored))
    }

    /// Persists the verdict on `bot_id`'s proposal.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is not in this bot's partition, was already
    /// promoted, the score is not a finite number, or the ledger cannot be
    /// written.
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
        let _guard = self.transitions.lock().await;
        let mut stored = match self
            .repository
            .get_proposal(bot_id.trim(), proposal_id)
            .await
            .map_err(TransitionError::Storage)?
        {
            Some(stored) if stored.proposal.state == ProposalState::Promoted => {
                return Err(TransitionError::AlreadyPromoted(proposal_id.to_string()));
            }
            Some(stored) => stored,
            None => return Err(BotLedgerError::ProposalNotFound(proposal_id.to_string()).into()),
        };
        stored.proposal.state = if passed {
            ProposalState::Evaluated
        } else {
            ProposalState::Rejected
        };
        stored.proposal.evaluation = Some(ProposalEvaluation {
            score,
            passed,
            notes: reasons,
        });
        let state_name = if stored.proposal.state == ProposalState::Rejected {
            "rejected"
        } else {
            "evaluated"
        };
        let outcome = match &stored.proposal.evaluation {
            Some(evaluation) => format!(
                "proposal '{}' {state_name} with score {}: {}",
                stored.proposal.id, evaluation.score, evaluation.notes
            ),
            None => format!("proposal '{}' {state_name}", stored.proposal.id),
        };
        let event = TimelineEvent::new(
            &stored.proposal.bot_id,
            actor.as_deref().unwrap_or(DEFAULT_ACTOR),
            state_name,
            outcome,
        )
        .with_proposal(&stored.proposal.id)
        .with_skill(&stored.proposal.skill);
        // One write: the verdict and its timeline entry commit together, and
        // the update is refused when the proposal left this bot's partition.
        self.repository
            .commit_evaluation(&stored, event)
            .await
            .map_err(TransitionError::Storage)?;
        Ok(proposal_view(&stored))
    }

    /// Promotes an evaluated proposal into a revision active for `bot_id` only.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is not in this bot's partition, has not passed
    /// evaluation, or the ledger cannot be written.
    pub async fn promote(
        &self,
        bot_id: &str,
        proposal_id: &str,
        actor: Option<String>,
    ) -> Result<RevisionView, TransitionError> {
        let bot_id = bot_key(bot_id)?;
        let _guard = self.transitions.lock().await;
        let stored = self
            .repository
            .get_proposal(bot_id, proposal_id)
            .await
            .map_err(TransitionError::Storage)?
            .ok_or_else(|| BotLedgerError::ProposalNotFound(proposal_id.to_string()))?;
        if stored.proposal.state != ProposalState::Evaluated {
            return Err(BotLedgerError::NotEvaluated(proposal_id.to_string()).into());
        }
        let revisions = self
            .repository
            .list_revisions(bot_id)
            .await
            .map_err(TransitionError::Storage)?;
        let revision = LearningRevision {
            id: next_revision_id(&revisions),
            bot_id: stored.proposal.bot_id.clone(),
            skill: stored.proposal.skill.clone(),
            version: next_version(&revisions, &stored.proposal.skill),
            body: stored.proposal.body.clone(),
            proposal_id: proposal_id.to_string(),
            rolled_back_from: None,
        };
        let event = TimelineEvent::new(
            &revision.bot_id,
            actor.as_deref().unwrap_or(DEFAULT_ACTOR),
            "promoted",
            format!(
                "revision {} of '{}' is active",
                revision.version, revision.skill
            ),
        )
        .with_proposal(proposal_id)
        .with_skill(&revision.skill)
        .with_revision(revision.version);
        // One write: the revision, the active pointer, the proposal state and
        // the timeline entry commit together or not at all.
        self.repository
            .commit_promotion(&revision, event)
            .await
            .map_err(TransitionError::Storage)?;
        Ok(revision_view(&revision))
    }

    /// Rolls `bot_id`'s active revision for a skill back to the named revision.
    ///
    /// # Errors
    ///
    /// Fails when the revision is not one of this bot's revisions for the
    /// skill, or the ledger cannot be written.
    pub async fn rollback(
        &self,
        bot_id: &str,
        request: BotLearningRollbackRequest,
    ) -> Result<RevisionView, TransitionError> {
        let bot_id = bot_key(bot_id)?;
        let _guard = self.transitions.lock().await;
        let target = self
            .repository
            .get_revision(bot_id, &request.skill, request.revision)
            .await
            .map_err(TransitionError::Storage)?
            .ok_or_else(|| BotLedgerError::RevisionNotFound {
                skill: request.skill.clone(),
                version: request.revision,
            })?;
        let revisions = self
            .repository
            .list_revisions(bot_id)
            .await
            .map_err(TransitionError::Storage)?;
        let revision = LearningRevision {
            id: next_revision_id(&revisions),
            bot_id: bot_id.to_string(),
            skill: request.skill.clone(),
            version: next_version(&revisions, &request.skill),
            body: target.body,
            proposal_id: format!("rollback-of-{}", request.revision),
            rolled_back_from: Some(request.revision),
        };
        let event = TimelineEvent::new(
            bot_id,
            request.actor.as_deref().unwrap_or(DEFAULT_ACTOR),
            "rolled_back",
            format!(
                "revision {} restored as revision {}",
                request.revision, revision.version
            ),
        )
        .with_skill(&revision.skill)
        .with_revision(revision.version);
        // One write: the revision, the active pointer and the timeline entry
        // commit together or not at all.
        self.repository
            .commit_rollback(&revision, event)
            .await
            .map_err(TransitionError::Storage)?;
        Ok(revision_view(&revision))
    }

    /// `bot_id`'s proposals, newest kept when `limit` is exceeded.
    ///
    /// # Errors
    ///
    /// Fails when the ledger cannot be read.
    pub async fn proposals(
        &self,
        bot_id: &str,
        state: Option<ProposalState>,
        limit: usize,
    ) -> Result<Vec<ProposalView>, TransitionError> {
        let rows = self.list_proposals(bot_id.trim()).await?;
        let mut views: Vec<ProposalView> = rows
            .iter()
            .filter(|row| state.is_none_or(|wanted| row.proposal.state == wanted))
            .map(proposal_view)
            .collect();
        let start = views.len().saturating_sub(limit);
        Ok(views.split_off(start))
    }

    /// `bot_id`'s timeline, oldest first, capped to the most recent `limit`.
    ///
    /// # Errors
    ///
    /// Fails when the ledger cannot be read.
    pub async fn timeline(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<TimelineEvent>, TransitionError> {
        self.repository
            .list_timeline(bot_id.trim(), Some(limit))
            .await
            .map_err(TransitionError::Storage)
    }

    /// `bot_id`'s whole partition.
    ///
    /// # Errors
    ///
    /// Fails when the ledger cannot be read.
    pub async fn ledger(&self, bot_id: &str) -> Result<LedgerView, TransitionError> {
        let bot_id = bot_id.trim();
        let proposals = self.list_proposals(bot_id).await?;
        let revisions = self
            .repository
            .list_revisions(bot_id)
            .await
            .map_err(TransitionError::Storage)?;
        let active = self
            .repository
            .active_revisions(bot_id)
            .await
            .map_err(TransitionError::Storage)?;
        let timeline = self
            .repository
            .list_timeline(bot_id, None)
            .await
            .map_err(TransitionError::Storage)?;
        let active_body = active
            .iter()
            .filter_map(|(skill, version)| {
                revisions
                    .iter()
                    .find(|revision| revision.skill == *skill && revision.version == *version)
                    .map(|revision| (skill.clone(), revision.body.clone()))
            })
            .collect();
        Ok(LedgerView {
            bot_id: bot_id.to_string(),
            proposals: proposals.iter().map(proposal_view).collect(),
            revisions: revisions.iter().map(revision_view).collect(),
            active,
            active_body,
            timeline,
        })
    }

    async fn list_proposals(&self, bot_id: &str) -> Result<Vec<StoredProposal>, TransitionError> {
        self.repository
            .list_proposals(bot_id)
            .await
            .map_err(TransitionError::Storage)
    }
}

/// Trim and validate the bot id, the ledger's own first check.
fn bot_key(bot_id: &str) -> Result<&str, TransitionError> {
    let trimmed = bot_id.trim();
    if trimmed.is_empty() {
        Err(BotLedgerError::EmptyBotId.into())
    } else {
        Ok(trimmed)
    }
}

/// The next proposal id for one bot: ids are local to the bot and never
/// reused, so the highest stored suffix plus one.
fn next_proposal_id(proposals: &[StoredProposal]) -> String {
    let highest = proposals
        .iter()
        .filter_map(|row| row.proposal.id.strip_prefix("proposal-"))
        .filter_map(|raw| raw.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("proposal-{}", highest + 1)
}

/// The next revision id for one bot.
fn next_revision_id(revisions: &[LearningRevision]) -> String {
    let highest = revisions
        .iter()
        .filter_map(|revision| revision.id.strip_prefix("revision-"))
        .filter_map(|raw| raw.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("revision-{}", highest + 1)
}

/// The next version of `skill`: versions are per skill, never per bot.
fn next_version(revisions: &[LearningRevision], skill: &str) -> u64 {
    revisions
        .iter()
        .filter(|revision| revision.skill == skill)
        .map(|revision| revision.version)
        .max()
        .unwrap_or(0)
        + 1
}

fn proposal_view(stored: &StoredProposal) -> ProposalView {
    let proposal = &stored.proposal;
    ProposalView {
        id: proposal.id.clone(),
        bot_id: proposal.bot_id.clone(),
        name: proposal.skill.clone(),
        body: proposal.body.clone(),
        state: proposal.state,
        evaluation: proposal
            .evaluation
            .as_ref()
            .map(|evaluation| EvaluationView {
                score: evaluation.score,
                passed: evaluation.passed,
                reasons: evaluation.notes.clone(),
            }),
        evidence: stored.evidence.clone(),
        confidence: stored.confidence,
        salience: stored.salience,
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

fn request_context(
    hub: &BotLearningHub,
    principal: &Principal,
) -> Result<(BotLearningHub, String), Response> {
    if !principal.is_authenticated() {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "authentication is required for bot learning",
                "code": "unauthorized"
            })),
        )
            .into_response());
    }

    let owner_id = phoenix_api_kernel::memory_owner_for_principal(principal);
    Ok((hub.scoped_to(&owner_id), principal.id.to_string()))
}

async fn propose(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path(bot_id): Path<String>,
    Json(mut request): Json<ProposeRequest>,
) -> Response {
    let (hub, actor) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    request.actor = Some(actor);
    match hub.propose(&bot_id, request).await {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn list_proposals(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path(bot_id): Path<String>,
    Query(query): Query<ProposalQuery>,
) -> Response {
    let (hub, _) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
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
    match hub
        .proposals(&bot_id, filter, query.limit.unwrap_or(DEFAULT_LIMIT))
        .await
    {
        Ok(proposals) => Json(json!({
            "bot_id": bot_id.trim(),
            "proposals": proposals,
            "count": proposals.len(),
        }))
        .into_response(),
        Err(error) => error.into_response(),
    }
}

async fn evaluate(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path((bot_id, proposal_id)): Path<(String, String)>,
    Json(mut request): Json<EvaluateRequest>,
) -> Response {
    let (hub, actor) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    request.actor = Some(actor);
    match hub.evaluate(&bot_id, &proposal_id, request).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn promote(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path((bot_id, proposal_id)): Path<(String, String)>,
    Json(_request): Json<PromoteRequest>,
) -> Response {
    let (hub, actor) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    match hub.promote(&bot_id, &proposal_id, Some(actor)).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn rollback(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path(bot_id): Path<String>,
    Json(mut request): Json<BotLearningRollbackRequest>,
) -> Response {
    let (hub, actor) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    request.actor = Some(actor);
    match hub.rollback(&bot_id, request).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn timeline(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path(bot_id): Path<String>,
    Query(query): Query<TimelineQuery>,
) -> Response {
    let (hub, _) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    match hub
        .timeline(&bot_id, query.limit.unwrap_or(DEFAULT_LIMIT))
        .await
    {
        Ok(events) => Json(json!({
            "bot_id": bot_id.trim(),
            "timeline": events,
            "count": events.len(),
        }))
        .into_response(),
        Err(error) => error.into_response(),
    }
}

async fn ledger(
    Extension(hub): Extension<Arc<BotLearningHub>>,
    Extension(principal): Extension<Principal>,
    Path(bot_id): Path<String>,
) -> Response {
    let (hub, _) = match request_context(&hub, &principal) {
        Ok(context) => context,
        Err(response) => return response,
    };
    match hub.ledger(&bot_id).await {
        Ok(view) => Json(view).into_response(),
        Err(error) => error.into_response(),
    }
}
