//! HTTP routes for identity: setup, registration, login, sessions and personal access tokens.
//!
//! The routes are the only place that turns an HTTP request into an account operation. The
//! [`AuthService`] owns the rules; these handlers only translate between JSON and the service.

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use phoenix_identity::{Action, Permission, Principal, Resource, Role};

use crate::AppState;

/// The identity routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/setup-status", get(setup_status))
        .route("/api/v1/auth/providers", get(list_providers))
        .route("/api/v1/auth/roles", get(list_roles))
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

/// Body of `POST /api/v1/auth/initialize`.
#[derive(Debug, Deserialize)]
pub struct InitializeRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Body of `POST /api/v1/auth/register`.
#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Body of `POST /api/v1/auth/login/local`.
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// Body of `POST /api/v1/auth/change-password`.
#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// Body of `POST /api/v1/auth/pats`.
#[derive(Debug, Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

/// `GET /api/v1/auth/setup-status` — whether the installation still needs its first account.
pub async fn setup_status(State(state): State<AppState>) -> Response {
    let needs_setup = state.auth.needs_setup().await.unwrap_or(true);
    Json(json!({
        "needs_setup": needs_setup,
        "auth_enabled": state.auth.is_enabled(),
        "registration_enabled": state.auth.allows_registration(),
        "providers": providers(),
    }))
    .into_response()
}

/// `GET /api/v1/auth/providers` — the authentication providers this build supports.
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

/// `POST /api/v1/auth/initialize` — create the first owner account.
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

/// `POST /api/v1/auth/register` — create an account when registration is enabled.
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

/// `POST /api/v1/auth/login/local` — exchange credentials for a session cookie.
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

/// `POST /api/v1/auth/logout` — revoke the current session.
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = state.session_token(&headers);
    let revoked = match token {
        Some(token) => state.auth.logout(&token).await.unwrap_or(false),
        None => false,
    };
    let mut response = Json(json!({"revoked": revoked})).into_response();
    // Always clear the cookie, even when the token was already invalid.
    let expired = format!(
        "{}=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax",
        state.auth.cookie_name()
    );
    response
        .headers_mut()
        .append(header::SET_COOKIE, expired.parse().unwrap());
    response
}

/// `GET /api/v1/auth/me` — the resolved principal.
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

/// `POST /api/v1/auth/change-password` — change the current user's password.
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

/// `GET /api/v1/auth/pats` — list the current user's personal access tokens.
pub async fn list_tokens(State(state): State<AppState>, principal: Principal) -> Response {
    match state.store.list_personal_access_tokens(principal.id).await {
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

/// `POST /api/v1/auth/pats` — issue a personal access token.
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
            // The plaintext token is shown exactly once.
            "token": token,
        }))
        .into_response(),
        Err(error) => auth_error(error),
    }
}

/// `DELETE /api/v1/auth/pats/{pat_id}` — revoke a personal access token.
pub async fn revoke_token(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Path(pat_id): axum::extract::Path<String>,
) -> Response {
    let Ok(id) = pat_id.parse::<phoenix_identity::TokenId>() else {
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

/// `GET /api/user-profile` — the current user's profile.
pub async fn get_profile(State(state): State<AppState>, principal: Principal) -> Response {
    let display_name = match state.store.get_user(principal.id).await {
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

/// Body of `PUT /api/user-profile`.
#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    #[serde(default)]
    pub display_name: Option<String>,
}

/// `PUT /api/user-profile` — update the current user's display name.
pub async fn update_profile(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<UpdateProfileRequest>,
) -> Response {
    let Some(user) = state.store.get_user(principal.id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "user not found");
    };
    let display_name = body.display_name.clone().or(user.display_name.clone());
    // The profile is the only mutable account field, so it is written directly.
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

/// `GET /api/v1/auth/roles` — the roles and permissions this deployment recognizes.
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

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

/// The permission a caller needs for a given resource and action.
pub fn permission(resource: Resource, action: Action) -> Permission {
    Permission::new(resource, action)
}

/// A response describing the signed-in user, used by the browser workspace.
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
