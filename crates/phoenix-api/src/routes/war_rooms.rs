//! The war room routes.
//!
//! A war room is a staged group deliberation: several perspectives answer a question in
//! rounds, and a quorum policy decides when the room has agreed. The room is durable and
//! the agreement is measured from what was recorded.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The war room routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/war-rooms", get(list_rooms).post(create_room))
        .route("/api/war-rooms/{room_id}", get(read_room))
        .route("/api/war-rooms/{room_id}/contributions", post(contribute))
}

/// The body of a room.
#[derive(Debug, Deserialize)]
pub struct CreateRoomRequest {
    /// The question the room deliberates.
    pub question: String,
    /// The quorum policy: `any`, `majority`, `supermajority` or `all`.
    #[serde(default)]
    pub policy: Option<String>,
}

/// The body of a contribution.
#[derive(Debug, Deserialize)]
pub struct ContributionRequest {
    /// Who contributes.
    pub author: String,
    /// The stance: `supports`, `opposes` or `unsure`.
    pub stance: String,
    /// The contribution.
    pub body: String,
}

/// The query for the room list.
#[derive(Debug, Deserialize)]
pub struct RoomQuery {
    /// Only the rooms in this state.
    state: Option<String>,
    /// The maximum number of rooms to return.
    limit: Option<usize>,
}

/// Open a war room.
async fn create_room(
    State(state): State<AppState>,
    Json(body): Json<CreateRoomRequest>,
) -> Response {
    let policy = body.policy.unwrap_or_else(|| "any".to_string());
    match state.store.create_war_room(&body.question, &policy).await {
        Ok(room) => (StatusCode::CREATED, Json(json!({"data": room_json(&room)}))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The war rooms.
async fn list_rooms(
    State(state): State<AppState>,
    Query(query): Query<RoomQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state
        .store
        .list_war_rooms(query.state.as_deref(), limit)
        .await
    {
        Ok(rooms) => Json(json!({
            "data": rooms.iter().map(room_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// One room with its contributions and the agreement.
async fn read_room(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
) -> Response {
    let Some(room) = state.store.get_war_room(&room_id).await.ok().flatten() else {
        return crate::api_error(StatusCode::NOT_FOUND, "war room not found");
    };
    let contributions = state
        .store
        .list_war_contributions(&room_id, 1_000)
        .await
        .unwrap_or_default();
    let supporting = contributions
        .iter()
        .filter(|contribution| contribution.stance == "supports")
        .count();
    let opposing = contributions
        .iter()
        .filter(|contribution| contribution.stance == "opposes")
        .count();
    let unsure = contributions
        .iter()
        .filter(|contribution| contribution.stance == "unsure")
        .count();
    Json(json!({
        "data": room_json(&room),
        "contributions": contributions
            .iter()
            .map(contribution_json)
            .collect::<Vec<_>>(),
        "tally": json!({
            "supports": supporting,
            "opposes": opposing,
            "unsure": unsure,
        }),
    }))
    .into_response()
}

/// Add a contribution to a room.
async fn contribute(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Json(body): Json<ContributionRequest>,
) -> Response {
    match state
        .store
        .add_war_contribution(&room_id, &body.author, &body.stance, &body.body)
        .await
    {
        Ok((contribution, room, agreed)) => Json(json!({
            "data": contribution_json(&contribution),
            "room": room.as_ref().map(room_json),
            "agreed": agreed,
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The JSON shape of a room.
fn room_json(room: &phoenix_storage::war_rooms::WarRoom) -> Value {
    json!({
        "id": room.id,
        "question": room.question,
        "policy": room.policy,
        "state": room.state,
        "rounds": room.rounds,
        "created_at": room.created_at,
        "closed_at": room.closed_at,
    })
}

/// The JSON shape of a contribution.
fn contribution_json(contribution: &phoenix_storage::war_rooms::WarContribution) -> Value {
    json!({
        "id": contribution.id,
        "room_id": contribution.room_id,
        "round": contribution.round,
        "author": contribution.author,
        "stance": contribution.stance,
        "body": contribution.body,
        "created_at": contribution.created_at,
    })
}
