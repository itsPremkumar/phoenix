use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use phoenix_agent::delegation::DelegationSwitch;
use phoenix_api_kernel::auth::AuthService;
use phoenix_security::identity::{Action, Permission, Principal, Resource};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/delegation/routing", get(delegation_routing))
        .route("/api/delegation/backend", put(select_backend))
        .route("/api/runs/{run_id}/delegations", get(list_run_delegations))
        .route("/api/mcp/spend", get(mcp_spend))
}

#[derive(Debug, Deserialize)]
pub struct McpSpendQuery {
    pub server: String,
    #[serde(default)]
    pub session: Option<String>,
}

async fn mcp_spend(State(state): State<AppState>, Query(query): Query<McpSpendQuery>) -> Response {
    let session = query.session.unwrap_or_else(|| "default".to_string());
    match state.tools.mcp_spend(&query.server, &session) {
        Some((spent, limit, unit)) => Json(json!({
            "server": query.server,
            "session": session,
            "spent": spent,
            "limit": if limit > 0.0 { serde_json::Value::from(limit) } else { serde_json::Value::Null },
            "unit": unit,
            "metered": true,
        }))
        .into_response(),
        None => Json(json!({
            "server": query.server,
            "session": session,
            "spent": 0.0,
            "limit": serde_json::Value::Null,
            "unit": "credits",
            "metered": false,
        }))
        .into_response(),
    }
}

async fn delegation_routing(State(state): State<AppState>) -> Response {
    let registry = state.agent.delegation_registry();
    let switch = state.agent.delegation_switch();
    let configured = switch.current();
    let active = registry.backend_info(&configured);
    let backends = registry
        .list_names()
        .into_iter()
        .map(|name| registry.backend_info(&name).to_value())
        .collect::<Vec<_>>();
    Json(json!({
        "configured": configured,
        "blocked_reason": if active.available { serde_json::Value::Null } else {
            serde_json::Value::String(active.reason.clone())
        },
        "backends": backends,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct BackendSelect {
    pub backend: String,
    #[serde(default)]
    pub rebuild_session: Option<String>,
}

/// The session a rebuild was actually requested for: trimmed, and absent when
/// the client sent a blank value. The old handler answered `rebuild_requested:
/// true` for `"   "` while recording nothing.
fn requested_rebuild_session(request: &BackendSelect) -> Option<&str> {
    request
        .rebuild_session
        .as_deref()
        .map(str::trim)
        .filter(|session| !session.is_empty())
}

async fn select_backend(
    State(state): State<AppState>,
    principal: Principal,
    Json(request): Json<BackendSelect>,
) -> Response {
    apply_backend_selection(
        &state.auth,
        state.agent.delegation_switch(),
        &principal,
        &request,
    )
}

/// The `PUT /api/delegation/backend` body, with its two runtime dependencies
/// passed explicitly so the authorization and switch semantics can be pinned
/// without a whole `AppState` (this route family cannot build one in tests).
fn apply_backend_selection(
    auth: &AuthService,
    switch: &DelegationSwitch,
    principal: &Principal,
    request: &BackendSelect,
) -> Response {
    if let Err(response) = require_backend_switch_permission(auth, principal) {
        return response;
    }
    if let Err(reason) = switch.set_backend(&request.backend) {
        return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &reason);
    }
    let rebuild_session = requested_rebuild_session(request);
    let rebuild_requested =
        rebuild_session.is_some_and(|session| switch.request_rebuild(session));
    Json(json!({
        "configured": switch.current(),
        // Sessions that already ran keep the backend they pinned; the new
        // default reaches sessions without a pin, plus the named session when
        // one was rebuilt. The answer says which of those actually happened.
        "scope": if rebuild_requested {
            "process_default_and_named_session"
        } else {
            "process_default"
        },
        "rebuild_requested": rebuild_requested,
        "rebuild_session": rebuild_session,
    }))
    .into_response()
}

/// The delegation switch is one process-wide default, so changing it is a
/// global settings write, not a per-subagent action.
///
/// This is the exact `phoenix_api_kernel::require_permission` contract for
/// this route: an anonymous caller passes only while auth is disabled (the
/// local single-operator mode), everyone else needs `settings:write`. The
/// kernel function takes the whole `AppState`, which this crate cannot build
/// in tests, so the two pieces it reads are passed here directly.
fn require_backend_switch_permission(
    auth: &AuthService,
    principal: &Principal,
) -> Result<(), Response> {
    if !auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    auth.require(
        principal,
        Permission::new(Resource::Settings, Action::Write),
    )
    .map_err(phoenix_api_kernel::phoenix_error)
}

async fn list_run_delegations(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let repository = state.delegation_repository.as_ref().map(|repository| {
        if principal.can_own_resources() {
            repository.scoped_to(&principal.id.to_string())
        } else {
            repository.clone()
        }
    });
    let records = match repository {
        Some(repository) => match repository.list_delegations(&run_id).await {
            Ok(records) => records,
            Err(error) => {
                return phoenix_api_kernel::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &error.public_message(),
                );
            }
        },
        None => Vec::new(),
    };
    Json(json!({
        "data": records,
        "total": records.len(),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use axum::body::to_bytes;
    use phoenix_agent::delegation::DEFAULT_BACKEND;
    use phoenix_config::Config;
    use phoenix_core::{PhoenixError, Result};
    use phoenix_security::identity::{Role, SessionId, TokenId, UserId};
    use phoenix_storage_surrealdb::{
        IdentityRepository, OwnedResource, PersonalAccessTokenRow, PersonalAccessTokenSummary,
        SessionRow, UserRow,
    };
    use serde_json::Value;

    use super::*;

    fn request(rebuild: Option<&str>) -> BackendSelect {
        BackendSelect {
            backend: DEFAULT_BACKEND.to_owned(),
            rebuild_session: rebuild.map(str::to_owned),
        }
    }

    #[test]
    fn a_blank_rebuild_session_is_not_reported_as_requested() {
        assert_eq!(requested_rebuild_session(&request(None)), None);
        assert_eq!(requested_rebuild_session(&request(Some(""))), None);
        assert_eq!(requested_rebuild_session(&request(Some("   "))), None);
        assert_eq!(
            requested_rebuild_session(&request(Some(" thread-1 "))),
            Some("thread-1")
        );
    }

    /// `AuthService` cannot exist without an identity repository, but the
    /// permission gate only reads the RBAC policy. Every identity operation
    /// fails instead of fabricating an empty answer, so a test that ever made
    /// authorization consult identity would fail with this message.
    struct InertIdentityRepository;

    fn inert_identity_error() -> PhoenixError {
        PhoenixError::Storage(
            "the delegation backend switch gate must not consult the identity repository".into(),
        )
    }

    macro_rules! inert_identity_repository {
        ($(async fn $name:ident($($argument:ident: $ty:ty),* $(,)?) -> $ret:ty;)*) => {
            #[async_trait::async_trait]
            impl IdentityRepository for InertIdentityRepository {
                $(
                    async fn $name(&self, $($argument: $ty),*) -> $ret {
                        $(let _ = $argument;)*
                        Err(inert_identity_error())
                    }
                )*
            }
        };
    }

    inert_identity_repository! {
        async fn create_user(
            id: UserId,
            email: &str,
            display_name: Option<&str>,
            password_hash: &str,
            roles: &[String],
        ) -> Result<()>;
        async fn get_user(id: UserId) -> Result<Option<UserRow>>;
        async fn get_user_by_email(email: &str) -> Result<Option<UserRow>>;
        async fn count_users() -> Result<usize>;
        async fn list_users() -> Result<Vec<UserRow>>;
        async fn set_user_password(id: UserId, password_hash: &str) -> Result<()>;
        async fn set_user_roles(id: UserId, roles: &[String]) -> Result<()>;
        async fn set_user_status(id: UserId, status: &str) -> Result<()>;
        async fn set_user_display_name(id: UserId, display_name: Option<&str>) -> Result<()>;
        async fn touch_user_login(id: UserId) -> Result<()>;
        async fn create_session(
            id: SessionId,
            user_id: UserId,
            token_hash: &str,
            expires_at: &str,
            user_agent: Option<&str>,
            ip: Option<&str>,
        ) -> Result<()>;
        async fn get_session_by_token_hash(token_hash: &str) -> Result<Option<SessionRow>>;
        async fn revoke_session(id: SessionId) -> Result<bool>;
        async fn revoke_user_sessions(user_id: UserId) -> Result<usize>;
        async fn purge_expired_sessions(before: &str) -> Result<usize>;
        async fn create_personal_access_token(
            id: TokenId,
            user_id: UserId,
            name: &str,
            token_hash: &str,
            scopes: &[String],
            expires_at: Option<&str>,
        ) -> Result<()>;
        async fn get_personal_access_token_by_hash(
            token_hash: &str,
        ) -> Result<Option<PersonalAccessTokenRow>>;
        async fn touch_personal_access_token(id: TokenId) -> Result<()>;
        async fn list_personal_access_tokens(
            user_id: UserId,
        ) -> Result<Vec<PersonalAccessTokenSummary>>;
        async fn revoke_personal_access_token(id: TokenId, user_id: UserId) -> Result<bool>;
        async fn kv_get(key: &str) -> Result<Option<String>>;
        async fn kv_set(key: &str, value: &str) -> Result<()>;
        async fn kv_del(key: &str) -> Result<bool>;
        async fn claim_legacy_rows(owner: UserId) -> Result<Vec<(OwnedResource, usize)>>;
    }

    fn auth_service(enabled: bool) -> AuthService {
        let mut config = Config::default();
        config.auth.enabled = enabled;
        AuthService::with_repository(&config, Arc::new(InertIdentityRepository))
            .expect("the default RBAC policy must build")
    }

    #[test]
    fn an_anonymous_caller_cannot_write_the_process_wide_backend_switch() {
        let auth = auth_service(true);
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        let response = apply_backend_selection(
            &auth,
            &switch,
            &Principal::anonymous(),
            // A backend that is not installed: without the gate the handler
            // would answer 400 from backend validation instead of 403.
            &BackendSelect {
                backend: "not-an-installed-backend".to_owned(),
                rebuild_session: None,
            },
        );
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "the permission gate, not backend validation, must refuse first"
        );
        assert_eq!(
            switch.current(),
            DEFAULT_BACKEND,
            "the process-wide switch was not written"
        );
    }

    #[test]
    fn a_viewer_is_denied_because_the_switch_is_a_settings_write() {
        let auth = auth_service(true);
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        let viewer = Principal::user(
            UserId::new(),
            "viewer@example.com",
            BTreeSet::from([Role::Viewer]),
        );
        let response = apply_backend_selection(
            &auth,
            &switch,
            &viewer,
            // A viewer may read settings; only the write is refused.
            &request(None),
        );
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn an_anonymous_caller_stays_allowed_only_while_auth_is_disabled() {
        let auth = auth_service(false);
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        let response = apply_backend_selection(
            &auth,
            &switch,
            &Principal::anonymous(),
            &request(None),
        );
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn an_owner_switches_the_backend_and_requests_the_named_rebuild() {
        let auth = auth_service(true);
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        let response = apply_backend_selection(
            &auth,
            &switch,
            &Principal::local_operator(),
            &request(Some(" thread-1 ")),
        );
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            switch.take_rebuild("thread-1"),
            "the named session rebuild was recorded"
        );
        let body = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("the response body is readable");
        let body: Value = serde_json::from_slice(&body).expect("the response is JSON");
        assert_eq!(body["rebuild_requested"], true);
        assert_eq!(body["rebuild_session"], "thread-1");
        assert_eq!(body["scope"], "process_default_and_named_session");
    }
}
