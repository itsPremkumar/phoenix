//! The nested-group surfaces: the parent links and the relays.
//!
//! The parent links carry the kind in the body: a `visibility` link fans the group's
//! visibility out to another parent, an `authority` link names the group that decides.
//! There is at most one authority link, and the store refuses a second one.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// Resolve a group by name, or the response that says why it cannot be.
async fn resolve(
    state: &AppState,
    name: &str,
) -> Result<phoenix_storage_surrealdb::groups::GroupRow, Response> {
    match state.group_graph().get_group_by_name(name).await {
        Ok(Some(group)) => Ok(group),
        Ok(None) => Err(crate::api_error(StatusCode::NOT_FOUND, "group not found")),
        Err(error) => Err(crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            error.to_string(),
        )),
    }
}

/// The nested-group routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/groups/{name}/parents",
            get(list_parents).post(add_parent),
        )
        .route(
            "/api/groups/{name}/parents/{parent_id}",
            axum::routing::delete(remove_parent),
        )
        .route("/api/groups/{name}/relays", post(relay_message))
        .route("/api/groups/{name}/authority", get(get_authority_parent))
}

/// The query for the parent list.
#[derive(Debug, Deserialize)]
pub struct KindQuery {
    /// The kind to include. Without it every kind is returned.
    #[serde(default)]
    pub kind: Option<String>,
}

/// The body of a parent link.
#[derive(Debug, Deserialize)]
pub struct ParentRequest {
    /// The parent.
    pub parent_id: String,
    /// `visibility` or `authority`.
    #[serde(default = "visibility")]
    pub kind: String,
}

/// The default kind of a parent link.
fn visibility() -> String {
    "visibility".into()
}

/// The body of a relay.
#[derive(Debug, Deserialize)]
pub struct RelayRequest {
    /// The message to relay.
    pub message_id: String,
    /// The group the message goes to.
    pub to_group_id: String,
    /// How many hops the relay guard allows.
    #[serde(default)]
    pub max_hops: Option<usize>,
}

/// The parent links of a group.
async fn list_parents(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(query): Query<KindQuery>,
) -> Response {
    let group = match resolve(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let parents = match state.group_graph().list_group_parents(&group.id).await {
        Ok(parents) => parents,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
        }
    };
    let mut parents = parents;
    if let Some(kind) = &query.kind {
        parents.retain(|parent| &parent.kind == kind);
    }
    Json(json!({"data": {"group": name, "parents": parents}})).into_response()
}

/// Add a parent link to a group.
async fn add_parent(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<ParentRequest>,
) -> Response {
    let group = match resolve(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .group_graph()
        .add_group_parent(&group.id, &body.parent_id, &body.kind)
        .await
    {
        Ok(added) => Json(json!({
            "data": {
                "group": name,
                "parent_id": body.parent_id,
                "kind": body.kind,
                "added": added,
            }
        }))
        .into_response(),
        Err(why) if why.to_string().contains("already has an authority parent") => {
            crate::api_error(StatusCode::CONFLICT, why.to_string())
        }
        Err(why) => crate::api_error(StatusCode::BAD_REQUEST, why.to_string()),
    }
}

/// Remove a parent link.
async fn remove_parent(
    State(state): State<AppState>,
    Path((name, parent_id)): Path<(String, String)>,
    Query(query): Query<KindQuery>,
) -> Response {
    let kind = query.kind.unwrap_or_else(|| "visibility".into());
    let group = match resolve(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .group_graph()
        .remove_group_parent(&group.id, &parent_id, &kind)
        .await
    {
        Ok(true) => Json(json!({"data": {"removed": true}})).into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "no such parent link"),
        Err(why) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, why.to_string()),
    }
}

/// The parent that holds the authority over a group.
async fn get_authority_parent(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let group = match resolve(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.group_graph().authority_parent(&group.id).await {
        Ok(parent) => {
            Json(json!({"data": {"group": name, "authority_parent": parent}})).into_response()
        }
        Err(why) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, why.to_string()),
    }
}

/// Relay a message from this group to another.
async fn relay_message(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<RelayRequest>,
) -> Response {
    let max_hops = body
        .max_hops
        .unwrap_or(phoenix_storage_surrealdb::nested::DEFAULT_MAX_HOPS);
    match state
        .group_graph()
        .relay_group_message(&body.message_id, &name, &body.to_group_id, max_hops)
        .await
    {
        Ok(relay) => Json(json!({"data": relay})).into_response(),
        Err(why) if why.to_string().contains("hops") => {
            crate::api_error(StatusCode::CONFLICT, why.to_string())
        }
        Err(why) => crate::api_error(StatusCode::BAD_REQUEST, why.to_string()),
    }
}
