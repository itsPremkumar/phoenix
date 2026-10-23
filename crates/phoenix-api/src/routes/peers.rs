//! The peer-network routes.
//!
//! Cross-installation identity, invites, pairing and receipts. The transport reports
//! itself unavailable, because until a real libp2p adapter is wired, "reachable" would
//! be a lie, and the routes are not in the business of lying.

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use phoenix_storage::peers::TRANSPORT_STATE;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The peer routes.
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

/// The query for the peer list.
#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The discovered peers.
///
/// The transport state is reported beside them, and it is what the identities carry:
/// `unavailable` until a real adapter is wired. Discovery is advertisement, not proof
/// of reachability.
async fn list_peers(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(query): Query<LimitQuery>,
) -> Response {
    match state
        .store
        .list_peer_identities(query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => Json(json!({
            "data": {
                "transport_state": TRANSPORT_STATE,
                "peers": rows,
            }
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of an identity write.
#[derive(Debug, Deserialize)]
pub struct IdentityRequest {
    /// The identity's fingerprint, which is its durable identifier.
    pub fingerprint: String,
    /// The operator's name for the installation.
    pub name: String,
    /// The addresses the installation advertises.
    #[serde(default)]
    pub addresses: Vec<String>,
}

/// Record an identity.
///
/// The store reports the transport honestly whatever the body claims, so the route
/// does not carry a transport_state field at all: there is nothing here for a caller
/// to overclaim.
async fn upsert_identity(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<IdentityRequest>,
) -> Response {
    match state
        .store
        .upsert_peer_identity(&body.fingerprint, &body.name, &body.addresses)
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// The body of an invite.
#[derive(Debug, Deserialize)]
pub struct InviteRequest {
    /// The name the invite carries for the peer to see.
    #[serde(default)]
    pub suggested_name: String,
    /// How long the invite lives, in seconds. Clamped to 60..86400 by the store.
    #[serde(default)]
    pub ttl_secs: Option<i64>,
}

/// Produce an invite.
///
/// The code in the answer is the whole secret, and the payload a QR code would render.
/// The route reports that plainly, because the invite is single-use and it expires.
async fn create_invite(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<InviteRequest>,
) -> Response {
    match state
        .store
        .create_peer_invite(&body.suggested_name, None, body.ttl_secs.unwrap_or(3_600))
        .await
    {
        Ok(invite) => {
            (
                StatusCode::CREATED,
                Json(json!({
                    "data": {
                        "invite": invite,
                        // The code *is* the QR payload: what the operator projects has to
                        // be exactly what the peer needs, so it is carried verbatim.
                        "qr_payload": invite.code,
                    }
                })),
            )
                .into_response()
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// The body of an acceptance.
#[derive(Debug, Deserialize)]
pub struct AcceptRequest {
    /// The code that was carried over.
    pub code: String,
    /// The accepting installation's fingerprint.
    pub peer_id: String,
    /// Its name.
    pub peer_name: String,
}

/// Accept an invite.
async fn accept_invite(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<AcceptRequest>,
) -> Response {
    match state
        .store
        .accept_peer_invite(&body.code, &body.peer_id, &body.peer_name)
        .await
    {
        Ok((invite, pairing)) => {
            Json(json!({ "data": { "invite": invite, "pairing": pairing } })).into_response()
        }
        Err(error) => {
            let detail = error.to_string();
            if detail.contains("expired") {
                crate::api_error(StatusCode::GONE, detail)
            } else if detail.contains("already taken") || detail.contains("not found") {
                crate::api_error(StatusCode::CONFLICT, detail)
            } else {
                crate::api_error(StatusCode::BAD_REQUEST, detail)
            }
        }
    }
}

/// The pairing with a peer.
async fn get_pairing(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
) -> Response {
    match state.store.peer_pairing(&peer_id).await {
        Ok(pairing) => Json(json!({ "data": pairing })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of a pairing.
#[derive(Debug, Deserialize)]
pub struct PairRequest {
    /// What the peer may read: `reports`, `transcript` or `full`.
    #[serde(default = "default_scope")]
    pub scope: String,
    /// Whether the pair is hidden from the operator's lists.
    #[serde(default)]
    pub hide_from_ui: bool,
}

/// The default scope of a pairing.
fn default_scope() -> String {
    "reports".into()
}

/// Pair with a peer.
async fn pair(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
    Json(body): Json<PairRequest>,
) -> Response {
    match state
        .store
        .pair_with_peer(&peer_id, &body.scope, body.hide_from_ui)
        .await
    {
        Ok(pairing) => (StatusCode::CREATED, Json(json!({ "data": pairing }))).into_response(),
        Err(error) if error.to_string().contains("must be deleted before") => {
            crate::api_error(StatusCode::CONFLICT, error.to_string())
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// Revoke a pairing.
///
/// Revoking does not delete: the row stays, saying revoked, because "we used to be
/// paired" is a fact worth keeping, and because a deleted pairing loses the reason.
async fn revoke(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(peer_id): Path<String>,
) -> Response {
    match state.store.revoke_peer_pairing(&peer_id).await {
        Ok(true) => Json(json!({ "data": { "revoked": true } })).into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "no such live pairing"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The query for one receipt.
#[derive(Debug, Deserialize)]
pub struct ReceiptQuery {
    /// The message.
    pub message_id: String,
    /// The peer it went to.
    pub to_peer_id: String,
}

/// The receipt for a message and a peer.
async fn get_receipt(
    axum::extract::State(state): axum::extract::State<AppState>,
    Query(query): Query<ReceiptQuery>,
) -> Response {
    match state
        .store
        .peer_receipt(&query.message_id, &query.to_peer_id)
        .await
    {
        Ok(receipt) => Json(json!({ "data": receipt })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of a receipt.
#[derive(Debug, Deserialize)]
pub struct ReceiptRequest {
    /// The message.
    pub message_id: String,
    /// The peer it went to.
    pub to_peer_id: String,
    /// `sent`, `delivered`, `read` or `failed`. There is no default state a caller can
    /// fall into: say what happened.
    pub state: String,
    /// What actually happened, when it failed.
    #[serde(default)]
    pub detail: Option<String>,
}

/// Record a receipt.
async fn record_receipt(
    axum::extract::State(state): axum::extract::State<AppState>,
    Json(body): Json<ReceiptRequest>,
) -> Response {
    match state
        .store
        .record_peer_receipt(
            &body.message_id,
            &body.to_peer_id,
            &body.state,
            body.detail.as_deref(),
        )
        .await
    {
        Ok(receipt) => (StatusCode::CREATED, Json(json!({ "data": receipt }))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}
