//! Axum HTTP Router for `phoenix.superagent` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.superagent/v1/*`.

use axum::http::StatusCode;
use axum::{
    extract::{Path, Query, Request, State},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::api::routes::{
    ApprovalRequest, PanelApiError, PromotionQuery, ShadowAuditsQuery, ShadowReviewRequest,
    SuperagentPanelApi, TicketsQuery, UpdatePolicyRequest,
};

#[derive(Clone)]
pub struct SuperagentRouterState {
    pub api: Arc<SuperagentPanelApi>,
}

/// The host derives this identity from its resolved credentials. It is never
/// deserialized from an API body, source event, or model output.
#[derive(Debug, Clone)]
pub struct TrustedPanelActor {
    pub id: String,
}

#[derive(Debug, Clone, Copy)]
pub enum PanelAccessError {
    Unauthenticated,
    Forbidden,
}

/// Host-owned authentication/authorization policy. Plugins do not read tokens,
/// grant roles, or infer an owner from URL/body fields.
pub trait PanelAuthorizer: Send + Sync {
    fn authorize(
        &self,
        request: &Request,
        scope: &crate::engine::runtime::RuntimeScope,
    ) -> Result<TrustedPanelActor, PanelAccessError>;
}

#[derive(Clone)]
struct PanelGuard {
    scope: crate::engine::runtime::RuntimeScope,
    authorizer: Arc<dyn PanelAuthorizer>,
}

async fn authorize_panel(
    State(guard): State<PanelGuard>,
    mut request: Request,
    next: Next,
) -> Response {
    match guard.authorizer.authorize(&request, &guard.scope) {
        Ok(actor) => {
            request.extensions_mut().insert(actor);
            next.run(request).await
        }
        Err(error) => access_error(error),
    }
}

fn access_error(error: PanelAccessError) -> Response {
    let (status, message) = match error {
        PanelAccessError::Unauthenticated => (
            StatusCode::UNAUTHORIZED,
            "authenticated panel identity is required",
        ),
        PanelAccessError::Forbidden => (
            StatusCode::FORBIDDEN,
            "this identity cannot access the selected Superagent scope or action",
        ),
    };
    (status, Json(json!({"error":message}))).into_response()
}

#[derive(Clone)]
struct ProjectIndex {
    projects: Vec<(String, Arc<SuperagentPanelApi>)>,
    authorizer: Arc<dyn PanelAuthorizer>,
}

async fn list_projects(State(index): State<ProjectIndex>, request: Request) -> Response {
    // An authenticated caller with no matching projects sees an empty list,
    // not other owners' identifiers. Missing host identity fails closed.
    let mut authenticated = !matches!(
        index
            .authorizer
            .authorize(&request, &crate::engine::runtime::RuntimeScope::default()),
        Err(PanelAccessError::Unauthenticated)
    );
    let mut projects = Vec::new();
    for (id, api) in &index.projects {
        match index.authorizer.authorize(&request, api.scope()) {
            Ok(_) => {
                authenticated = true;
                projects.push(
                    json!({"id":id, "scope":api.scope(), "runtime_ready":api.runtime_ready()}),
                );
            }
            Err(PanelAccessError::Forbidden) => authenticated = true,
            Err(PanelAccessError::Unauthenticated) => {}
        }
    }
    if !authenticated {
        return access_error(PanelAccessError::Unauthenticated);
    }
    Json(json!({"projects":projects})).into_response()
}

/// One route contribution owns the installation-local compatibility panel and
/// every configured project. All project routes require the host policy.
pub fn create_router_with_projects(
    api: Arc<SuperagentPanelApi>,
    projects: Vec<(String, Arc<SuperagentPanelApi>)>,
    authorizer: Arc<dyn PanelAuthorizer>,
) -> Result<Router, String> {
    let mut router = create_router(api.clone())
        .merge(crate::api::routes::realtime_router(api.clone()))
        .layer(middleware::from_fn_with_state(
            PanelGuard {
                scope: api.scope().clone(),
                authorizer: authorizer.clone(),
            },
            authorize_panel,
        ));
    let mut ids = std::collections::HashSet::new();
    for (id, panel) in &projects {
        if id != &panel.scope().project
            || id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || !ids.insert(id)
        {
            return Err(
                "project panels require unique canonical, explicitly scoped identifiers".into(),
            );
        }
        router = router.nest(
            &format!("/projects/{id}"),
            create_router(panel.clone()).layer(middleware::from_fn_with_state(
                PanelGuard {
                    scope: panel.scope().clone(),
                    authorizer: authorizer.clone(),
                },
                authorize_panel,
            )),
        );
    }
    Ok(router.merge(
        Router::new()
            .route("/projects", get(list_projects))
            .with_state(ProjectIndex {
                projects,
                authorizer,
            }),
    ))
}

#[derive(Deserialize)]
pub struct AbortTicketRequest {
    pub reason: String,
}

pub fn create_router(api: Arc<SuperagentPanelApi>) -> Router {
    let state = SuperagentRouterState { api };

    Router::new()
        .route("/overview", get(get_overview))
        .route("/execution", get(get_execution))
        .route(
            "/eval/policy",
            get(get_eval_policy).post(update_eval_policy),
        )
        .route("/prompts", get(get_prompts))
        .route("/sources", get(get_sources))
        .route("/tickets", get(list_tickets))
        .route("/tickets/{id}/approval", post(post_approval))
        .route("/tickets/{id}/retry", post(retry_ticket))
        .route("/tickets/{id}/abort", post(abort_ticket))
        .route("/shadow-audits", get(list_shadow_audits))
        .route("/shadow-audits/{id}/review", post(review_shadow_audit))
        .route("/promotion", get(get_promotion))
        .with_state(state)
}

/// Render a panel-API result, mapping the A7 refusal conventions to their
/// status codes (unknown ticket → 404, wrong stage/state → 409) over the
/// file's `{"error": ...}` payload convention.
async fn panel_result(result: Result<Value, PanelApiError>) -> Response {
    match result {
        Ok(data) => Json(data).into_response(),
        Err(err) => render_panel_error(err).await,
    }
}

/// Render one [`PanelApiError`] as its HTTP response: the status reflects the
/// refusal kind and the body is the file's `{"error": ...}` payload.
pub(crate) async fn render_panel_error(err: PanelApiError) -> Response {
    let status = match err {
        PanelApiError::NotFound(_) => StatusCode::NOT_FOUND,
        PanelApiError::Conflict(_) => StatusCode::CONFLICT,
        PanelApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

async fn get_overview(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_overview().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_execution(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_execution().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_eval_policy(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_eval_policy().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn update_eval_policy(
    State(state): State<SuperagentRouterState>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Response {
    match state.api.update_eval_policy(req).await {
        Ok(()) => Json(json!({ "status": "policy_updated" })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_prompts(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_prompts().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_sources(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_sources().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

/// `GET /tickets?stage=person/approval` — the tickets tab with its
/// effective-stage filter (A7 approvals select pending decision rows).
async fn list_tickets(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<TicketsQuery>,
) -> Response {
    panel_result(state.api.list_tickets(query).await).await
}

/// `POST /tickets/{id}/approval` — record a person's durable approval
/// decision (A7). Unknown ticket → 404; not `person/approval` → 409.
async fn post_approval(
    State(state): State<SuperagentRouterState>,
    actor: Option<Extension<TrustedPanelActor>>,
    Path(id): Path<String>,
    Json(req): Json<ApprovalRequest>,
) -> Response {
    panel_result(match actor {
        Some(Extension(actor)) => state.api.post_approval_as(&id, req, &actor.id).await,
        None => state.api.post_approval(&id, req).await,
    })
    .await
}

/// `GET /shadow-audits` — the paged would-have-done feed (A5).
async fn list_shadow_audits(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<ShadowAuditsQuery>,
) -> Response {
    panel_result(state.api.get_shadow_audits(query).await).await
}

/// `GET /promotion` — per-rule promotion cards computed from the persisted
/// shadow audits (A5), under the operator's thresholds.
async fn get_promotion(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<PromotionQuery>,
) -> Response {
    panel_result(state.api.get_promotion(query).await).await
}

async fn review_shadow_audit(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
    Json(request): Json<ShadowReviewRequest>,
) -> Response {
    panel_result(state.api.review_shadow_audit(&id, request).await).await
}

async fn retry_ticket(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
) -> Response {
    match state.api.retry_ticket(&id).await {
        Ok(()) => Json(json!({ "status": "retrying", "ticket_id": id })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn abort_ticket(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
    Json(req): Json<AbortTicketRequest>,
) -> Response {
    match state.api.abort_ticket(&id, &req.reason).await {
        Ok(()) => Json(json!({ "status": "aborted", "ticket_id": id })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}
