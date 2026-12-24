use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::peers::TRANSPORT_STATE;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/peers", get(list_peers).post(upsert_identity))
        .route("/api/peers/invites", post(create_invite))
        .route("/api/peers/invites/accept", post(accept_invite))
        .route(
            "/api/peers/{peer_id}/pairing",
            get(get_pairing).post(pair).delete(revoke),
        )
        .route("/api/peers/receipts", get(get_receipt).post(record_receipt))
}

#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn list_peers(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(query): Query<LimitQuery>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .list_peer_identities(query.limit.unwrap_or(100))
                .await
        }
        None => {
            state
                .store
                .list_peer_identities(query.limit.unwrap_or(100))
                .await
        }
    };
    match result {
        Ok(rows) => Json(json!({
            "data": {
                "transport_state": TRANSPORT_STATE,
                "peers": rows,
            }
        }))
        .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct IdentityRequest {
    pub fingerprint: String,
    pub name: String,
    #[serde(default)]
    pub addresses: Vec<String>,
}

async fn upsert_identity(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<IdentityRequest>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .upsert_peer_identity(&body.fingerprint, &body.name, &body.addresses)
                .await
        }
        None => {
            state
                .store
                .upsert_peer_identity(&body.fingerprint, &body.name, &body.addresses)
                .await
        }
    };
    match result {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct InviteRequest {
    #[serde(default)]
    pub suggested_name: String,
    #[serde(default)]
    pub ttl_secs: Option<i64>,
}

async fn create_invite(
    axum::extract::State(state): axum::extract::State<AppState>,
    principal: Principal,
    Json(body): Json<InviteRequest>,
) -> Response {
    let owner_id = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .create_peer_invite(
                    &body.suggested_name,
                    Some(&owner_id),
                    body.ttl_secs.unwrap_or(3_600),
                )
                .await
        }
        None => {
            state
                .store
                .create_peer_invite(
                    &body.suggested_name,
                    Some(&owner_id),
                    body.ttl_secs.unwrap_or(3_600),
                )
                .await
        }
    };
    match result {
        Ok(invite) => (
            StatusCode::CREATED,
            Json(json!({
                "data": {
                    "invite": invite,
                    "qr_payload": invite.code,
                }
            })),
        )
            .into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct AcceptRequest {
    pub code: String,
    pub peer_id: String,
    pub peer_name: String,
}

async fn accept_invite(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<AcceptRequest>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .accept_peer_invite(&body.code, &body.peer_id, &body.peer_name)
                .await
        }
        None => {
            state
                .store
                .accept_peer_invite(&body.code, &body.peer_id, &body.peer_name)
                .await
        }
    };
    match result {
        Ok((invite, pairing)) => {
            if let Some(repository) = state.peer_repository.as_ref() {
                if let Err(error) = repository
                    .bind_peer_inbound_token(&body.peer_id, &body.code)
                    .await
                {
                    let _ = repository.revoke_peer_pairing(&body.peer_id).await;
                    return phoenix_api_kernel::api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!("the peer pairing was revoked because its bearer could not be stored: {error}"),
                    );
                }
            }
            Json(json!({ "data": { "invite": invite, "pairing": pairing } })).into_response()
        }
        Err(error) => {
            let detail = error.to_string();
            if detail.contains("expired") {
                phoenix_api_kernel::api_error(StatusCode::GONE, detail)
            } else if detail.contains("already taken") || detail.contains("not found") {
                phoenix_api_kernel::api_error(StatusCode::CONFLICT, detail)
            } else {
                phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, detail)
            }
        }
    }
}

async fn get_pairing(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => repository.peer_pairing(&peer_id).await,
        None => state.store.peer_pairing(&peer_id).await,
    };
    match result {
        Ok(pairing) => Json(json!({ "data": pairing })).into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct PairRequest {
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub hide_from_ui: bool,
}

fn default_scope() -> String {
    "reports".into()
}

async fn pair(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
    principal: Principal,
    Json(body): Json<PairRequest>,
) -> Response {
    let owner_id = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .pair_with_peer(&peer_id, &body.scope, body.hide_from_ui)
                .await
        }
        None => {
            state
                .store
                .pair_with_peer(&peer_id, &body.scope, body.hide_from_ui)
                .await
        }
    };
    match result {
        Ok(pairing) => {
            if let Some(repository) = state.peer_repository.as_ref() {
                if let Err(error) = repository
                    .bind_peer_conversation_owner(&peer_id, &owner_id)
                    .await
                {
                    return phoenix_api_kernel::api_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        error.to_string(),
                    );
                }
            }
            (StatusCode::CREATED, Json(json!({ "data": pairing }))).into_response()
        }
        Err(error) if error.to_string().contains("must be deleted before") => {
            phoenix_api_kernel::api_error(StatusCode::CONFLICT, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn revoke(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => repository.revoke_peer_pairing(&peer_id).await,
        None => state.store.revoke_peer_pairing(&peer_id).await,
    };
    match result {
        Ok(true) => Json(json!({ "data": { "revoked": true } })).into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such live pairing"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ReceiptQuery {
    pub message_id: String,
    pub to_peer_id: String,
}

async fn get_receipt(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(query): Query<ReceiptQuery>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .peer_receipt(&query.message_id, &query.to_peer_id)
                .await
        }
        None => {
            state
                .store
                .peer_receipt(&query.message_id, &query.to_peer_id)
                .await
        }
    };
    match result {
        Ok(receipt) => Json(json!({ "data": receipt })).into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ReceiptRequest {
    pub message_id: String,
    pub to_peer_id: String,
    pub state: String,
    #[serde(default)]
    pub detail: Option<String>,
}

async fn record_receipt(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<ReceiptRequest>,
) -> Response {
    let result = match state.peer_repository.as_ref() {
        Some(repository) => {
            repository
                .record_peer_receipt(
                    &body.message_id,
                    &body.to_peer_id,
                    &body.state,
                    body.detail.as_deref(),
                )
                .await
        }
        None => {
            state
                .store
                .record_peer_receipt(
                    &body.message_id,
                    &body.to_peer_id,
                    &body.state,
                    body.detail.as_deref(),
                )
                .await
        }
    };
    match result {
        Ok(receipt) => (StatusCode::CREATED, Json(json!({ "data": receipt }))).into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}
