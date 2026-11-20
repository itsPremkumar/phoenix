use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use phoenix_security::identity::{Action, Permission, Principal, Resource, Role};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/setup-status", get(setup_status))
        .route("/api/v1/auth/providers", get(list_providers))
        .route("/api/v1/auth/roles", get(list_roles))
        .route("/api/v1/auth/users", get(list_users))
        .route(
            "/api/v1/auth/users/{user_id}/roles",
            axum::routing::put(set_roles),
        )
        .route("/api/v1/auth/initialize", post(initialize))
        .route("/api/v1/auth/register", post(register))
        .route("/api/v1/auth/login/local", post(login))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/change-password", post(change_password))
        .route("/api/v1/auth/pats", get(list_tokens).post(create_token))
        .route(
            "/api/v1/auth/pats/{pat_id}",
            axum::routing::delete(revoke_token),
        )
        .route("/api/user-profile", get(get_profile).put(update_profile))
}

#[derive(Debug, Deserialize)]
pub struct InitializeRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

pub async fn setup_status(State(state): State<AppState>) -> Response {
    let needs_setup = match state.auth.needs_setup().await {
        Ok(needs_setup) => needs_setup,
        Err(error) => return auth_error(error),
    };
    Json(json!({
        "needs_setup": needs_setup,
        "auth_enabled": state.auth.is_enabled(),
        "registration_enabled": state.auth.allows_registration(),
        "providers": providers(),
    }))
    .into_response()
}

pub async fn list_providers(State(state): State<AppState>) -> Response {
    let mut all = providers();
    if state.auth.allows_registration() {
        all.push(json!({
            "id": "local",
            "name": "Email and password",
            "enabled": true,
            "registration": true,
        }));
    }
    Json(json!({"data": all})).into_response()
}

pub async fn initialize(
    State(state): State<AppState>,
    Json(body): Json<InitializeRequest>,
) -> Response {
    match state
        .auth
        .initialize(&body.email, &body.password, body.display_name.as_deref())
        .await
    {
        Ok(id) => Json(json!({
            "id": id.to_string(),
            "email": body.email,
            "created": true,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

pub async fn register(
    State(state): State<AppState>,
    Json(body): Json<RegisterRequest>,
) -> Response {
    match state
        .auth
        .register(&body.email, &body.password, body.display_name.as_deref())
        .await
    {
        Ok(id) => Json(json!({
            "id": id.to_string(),
            "email": body.email,
            "created": true,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

pub async fn login(State(state): State<AppState>, Json(body): Json<LoginRequest>) -> Response {
    match state.auth.login(&body.email, &body.password).await {
        Ok((token, user_id)) => {
            let cookie = build_session_cookie(&state, &token);
            let mut response = Json(json!({
                "id": user_id.to_string(),
                "email": body.email,
                "kind": "session",
            }))
            .into_response();
            response.headers_mut().append(header::SET_COOKIE, cookie);
            response
        }
        Err(error) => auth_error(error),
    }
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = state.session_token(&headers);
    let revoked = match token {
        Some(token) => state.auth.logout(&token).await.unwrap_or(false),
        None => false,
    };
    let mut response = Json(json!({"revoked": revoked})).into_response();
    // A Secure session cookie can only be cleared by a Secure deletion
    // cookie; without it browsers ignore the delete and leave a stale cookie.
    let secure = if state.auth.secure_cookies() { "; Secure" } else { "" };
    let expired = format!(
        "{}=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax{secure}",
        state.auth.cookie_name()
    );
    response
        .headers_mut()
        .append(header::SET_COOKIE, expired.parse().unwrap());
    response
}

pub async fn me(principal: Principal) -> Response {
    Json(json!({
        "id": principal.id.to_string(),
        "email": principal.email,
        "display_name": principal.display_name,
        "kind": principal.kind,
        "roles": principal
            .roles
            .iter()
            .map(|role| role.as_str().to_string())
            .collect::<Vec<_>>(),
        "scopes": principal.scopes.iter().cloned().collect::<Vec<_>>(),
        "authenticated": principal.is_authenticated(),
    }))
    .into_response()
}

pub async fn change_password(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ChangePasswordRequest>,
) -> Response {
    match state
        .auth
        .change_password(&principal, &body.current_password, &body.new_password)
        .await
    {
        Ok(()) => Json(json!({"changed": true})).into_response(),
        Err(error) => auth_error(error),
    }
}

pub async fn list_tokens(State(state): State<AppState>, principal: Principal) -> Response {
    match state
        .auth
        .identity()
        .list_personal_access_tokens(principal.id)
        .await
    {
        Ok(tokens) => {
            let data = tokens
                .into_iter()
                .map(|token| {
                    json!({
                        "id": token.id.to_string(),
                        "name": token.name,
                        "scopes": token.scopes,
                        "created_at": token.created_at,
                        "expires_at": token.expires_at,
                        "last_used_at": token.last_used_at,
                        "revoked_at": token.revoked_at,
                    })
                })
                .collect::<Vec<_>>();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => auth_error(error),
    }
}

pub async fn create_token(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateTokenRequest>,
) -> Response {
    match state
        .auth
        .create_personal_access_token(&principal, &body.name, &body.scopes, body.expires_in_days)
        .await
    {
        Ok((token, id)) => Json(json!({
            "id": id.to_string(),
            "name": body.name,
            "scopes": body.scopes,
            "token": token,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

pub async fn revoke_token(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Path(pat_id): axum::extract::Path<String>,
) -> Response {
    let Ok(id) = pat_id.parse::<phoenix_security::identity::TokenId>() else {
        return api_error(StatusCode::BAD_REQUEST, "invalid token identifier");
    };
    match state
        .store
        .revoke_personal_access_token(id, principal.id)
        .await
    {
        Ok(true) => Json(json!({"revoked": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "token not found"),
        Err(error) => auth_error(error),
    }
}

pub async fn get_profile(State(state): State<AppState>, principal: Principal) -> Response {
    let display_name = match state.auth.identity().get_user(principal.id).await {
        Ok(Some(user)) => user.display_name,
        Ok(None) => principal.display_name,
        Err(error) => return auth_error(error),
    };
    Json(json!({
        "id": principal.id.to_string(),
        "email": principal.email,
        "display_name": display_name,
        "roles": principal.roles.iter().map(|role| role.as_str()).collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    #[serde(default)]
    pub display_name: Option<String>,
}

pub async fn update_profile(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<UpdateProfileRequest>,
) -> Response {
    let Some(user) = state
        .auth
        .identity()
        .get_user(principal.id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "user not found");
    };
    let display_name = body.display_name.clone().or(user.display_name.clone());
    match state
        .store
        .set_user_display_name(user.id, display_name.as_deref())
        .await
    {
        Ok(()) => Json(json!({
            "id": principal.id.to_string(),
            "email": principal.email,
            "display_name": display_name,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

pub async fn list_roles(State(state): State<AppState>) -> Response {
    let policy = state.auth.policy();
    let data = Role::ALL
        .iter()
        .map(|role| {
            let grants = policy
                .grants_for(*role)
                .map(|set| {
                    set.iter()
                        .map(|permission| permission.to_string())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            json!({"role": role.as_str(), "permissions": grants})
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRolesRequest {
    pub roles: Vec<String>,
}

const USER_ADMIN: Permission = Permission::new(Resource::Users, Action::Admin);

pub async fn list_users(State(state): State<AppState>, principal: Principal) -> Response {
    if !state.auth.policy().allows(&principal, USER_ADMIN) {
        return auth_error(phoenix_core::PhoenixError::PermissionDenied(
            "only an owner may list the accounts of this installation".into(),
        ));
    }
    match state.auth.identity().list_users().await {
        Ok(users) => {
            let data: Vec<Value> = users
                .iter()
                .map(|user| {
                    json!({
                        "id": user.id.to_string(),
                        "email": user.email,
                        "display_name": user.display_name,
                        "roles": user.roles,
                        "status": user.status,
                        "created_at": user.created_at,
                    })
                })
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => auth_error(error),
    }
}

pub async fn set_roles(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Path(raw_id): axum::extract::Path<String>,
    Json(body): Json<SetRolesRequest>,
) -> Response {
    if !state.auth.policy().allows(&principal, USER_ADMIN) {
        return auth_error(phoenix_core::PhoenixError::PermissionDenied(
            "only an owner may change the roles of an account".into(),
        ));
    }
    let user_id: phoenix_security::identity::UserId = match raw_id.parse() {
        Ok(id) => id,
        Err(_) => {
            return auth_error(phoenix_core::PhoenixError::Invalid(
                "invalid user id".into(),
            ));
        }
    };
    if user_id == principal.id {
        return auth_error(phoenix_core::PhoenixError::Invalid(
            "an account may not change its own roles".into(),
        ));
    }
    let mut roles = Vec::with_capacity(body.roles.len());
    for name in &body.roles {
        match name.parse::<Role>() {
            Ok(role) => {
                if !roles.contains(&role) {
                    roles.push(role);
                }
            }
            Err(error) => {
                return auth_error(phoenix_core::PhoenixError::Invalid(error.to_string()));
            }
        }
    }
    let Some(target) = state.auth.identity().get_user(user_id).await.ok().flatten() else {
        return auth_error(phoenix_core::PhoenixError::NotFound {
            entity: "user",
            id: user_id.to_string(),
        });
    };
    let had_owner = target.roles.iter().any(|role| role == Role::Owner.as_str());
    let keeps_owner = roles.contains(&Role::Owner);
    if had_owner && !keeps_owner {
        let owners = match state.auth.identity().list_users().await {
            Ok(users) => users
                .iter()
                .filter(|user| user.roles.iter().any(|role| role == Role::Owner.as_str()))
                .count(),
            Err(error) => return auth_error(error),
        };
        if owners <= 1 {
            return auth_error(phoenix_core::PhoenixError::Invalid(
                "the last owner may not lose the owner role".into(),
            ));
        }
    }
    let names: Vec<String> = roles.iter().map(|role| role.as_str().to_string()).collect();
    match state.auth.identity().set_user_roles(user_id, &names).await {
        Ok(()) => Json(json!({
            "id": user_id.to_string(),
            "roles": names,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

fn providers() -> Vec<Value> {
    vec![json!({
        "id": "local",
        "name": "Email and password",
        "enabled": true,
        "registration": false,
    })]
}

fn build_session_cookie(state: &AppState, token: &str) -> header::HeaderValue {
    let mut cookie = format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Lax",
        state.auth.cookie_name()
    );
    if state.auth.secure_cookies() {
        cookie.push_str("; Secure");
    }
    cookie.parse().unwrap_or_else(|_| {
        header::HeaderValue::from_static("phoenix_session=; Path=/; HttpOnly; Max-Age=0")
    })
}

fn auth_error(error: phoenix_core::PhoenixError) -> Response {
    use phoenix_core::ErrorClass;
    let status = match error.class() {
        ErrorClass::Permission => StatusCode::FORBIDDEN,
        ErrorClass::NotFound => StatusCode::NOT_FOUND,
        ErrorClass::Validation => StatusCode::BAD_REQUEST,
        ErrorClass::Configuration => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, &error.public_message())
}

use crate::routes::api_error_json as api_error;

pub fn permission(resource: Resource, action: Action) -> Permission {
    Permission::new(resource, action)
}

#[derive(Debug, Serialize)]
pub struct ProfileResponse {
    pub id: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub roles: Vec<String>,
}

impl From<&Principal> for ProfileResponse {
    fn from(principal: &Principal) -> Self {
        Self {
            id: principal.id.to_string(),
            email: principal.email.clone(),
            display_name: principal.display_name.clone(),
            roles: principal
                .roles
                .iter()
                .map(|role| role.as_str().to_string())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use tower::ServiceExt;

    const ORIGIN: &str = "http://127.0.0.1:3033";
    const PASSWORD: &str = "Isolated-Owner-2026!";

    async fn application() -> Router {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .unwrap();
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let mut config = phoenix_config::Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        config.server.cors_origins = vec![ORIGIN.into()];
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        crate::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            crate::Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..Default::default()
            },
        )
    }

    async fn request(
        app: &Router,
        method: &str,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        origin: Option<&str>,
    ) -> Response {
        let mut request = axum::http::Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let body = if let Some(body) = body {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        } else {
            Body::empty()
        };
        app.clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn value(response: Response) -> Value {
        serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn browser_cookie_login_origin_guards_revocation_and_stale_cookie_reauthentication() {
        let app = application().await;
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, None, None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            value(request(&app, "GET", "/api/v1/auth/setup-status", None, None, None).await).await
                ["needs_setup"],
            true
        );
        let credentials = json!({"email":"owner@phoenix.fixture", "password":PASSWORD});
        let initialize = request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(credentials.clone()),
            None,
            Some(ORIGIN),
        )
        .await;
        assert_eq!(initialize.status(), StatusCode::OK);
        assert_eq!(
            value(request(&app, "GET", "/api/v1/auth/setup-status", None, None, None).await).await
                ["needs_setup"],
            false
        );
        let login = request(
            &app,
            "POST",
            "/api/v1/auth/login/local",
            Some(credentials.clone()),
            None,
            Some(ORIGIN),
        )
        .await;
        assert_eq!(login.status(), StatusCode::OK);
        let set_cookie = login.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Lax"));
        assert!(
            !set_cookie.contains("; Secure"),
            "only the explicit HTTP fixture disables Secure"
        );
        let cookie = set_cookie.split(';').next().unwrap().to_owned();
        let me =
            value(request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None).await).await;
        assert_eq!(me["authenticated"], true);
        assert_eq!(me["kind"], "session");
        assert_eq!(me["email"], "owner@phoenix.fixture");
        assert!(me["roles"].as_array().unwrap().contains(&json!("owner")));

        for origin in [None, Some("null"), Some("http://attacker.example")] {
            assert_eq!(
                request(
                    &app,
                    "POST",
                    "/api/v1/auth/logout",
                    None,
                    Some(&cookie),
                    origin
                )
                .await
                .status(),
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None)
                .await
                .status(),
            StatusCode::OK
        );
        let logout = request(
            &app,
            "POST",
            "/api/v1/auth/logout",
            None,
            Some(&cookie),
            Some(ORIGIN),
        )
        .await;
        assert_eq!(logout.status(), StatusCode::OK);
        assert!(logout.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0"));
        assert_eq!(value(logout).await["revoked"], true);
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let reauthenticated = request(
            &app,
            "POST",
            "/api/v1/auth/login/local",
            Some(credentials),
            Some(&cookie),
            Some(ORIGIN),
        )
        .await;
        assert_eq!(reauthenticated.status(), StatusCode::OK);
        assert!(reauthenticated.headers().contains_key(header::SET_COOKIE));
    }
}
