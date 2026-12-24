use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::{AppState, Principal};

async fn resolve(
    state: &AppState,
    name: &str,
    owner: &str,
) -> Result<phoenix_storage_surrealdb::groups::GroupRow, Response> {
    // `{name}` carries either the display name or the immutable room id
    // (`room_id` in the API payload); see `room_lookup`.
    match super::room_lookup::find_group(state, name, owner).await {
        Ok(Some(group)) => Ok(group),
        Ok(None) => Err(phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            "group not found",
        )),
        Err(error) => Err(phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            error.to_string(),
        )),
    }
}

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

#[derive(Debug, Deserialize)]
pub struct KindQuery {
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ParentRequest {
    pub parent_id: String,
    #[serde(default = "visibility")]
    pub kind: String,
}

fn visibility() -> String {
    "visibility".into()
}

#[derive(Debug, Deserialize)]
pub struct RelayRequest {
    pub message_id: String,
    pub to_group_id: String,
    #[serde(default)]
    pub max_hops: Option<usize>,
}

async fn list_parents(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Query(query): Query<KindQuery>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let parents = match state.group_graph().list_group_parents(&group.id).await {
        Ok(parents) => parents,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    let mut parents = parents;
    if let Some(kind) = &query.kind {
        parents.retain(|parent| &parent.kind == kind);
    }
    Json(json!({"data": {"group": name, "parents": parents}})).into_response()
}

async fn add_parent(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ParentRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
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
            phoenix_api_kernel::api_error(StatusCode::CONFLICT, why.to_string())
        }
        Err(why) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, why.to_string()),
    }
}

async fn remove_parent(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, parent_id)): Path<(String, String)>,
    Query(query): Query<KindQuery>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let kind = query.kind.unwrap_or_else(|| "visibility".into());
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .group_graph()
        .remove_group_parent(&group.id, &parent_id, &kind)
        .await
    {
        Ok(true) => Json(json!({"data": {"removed": true}})).into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such parent link"),
        Err(why) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, why.to_string())
        }
    }
}

async fn get_authority_parent(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.group_graph().authority_parent(&group.id).await {
        Ok(parent) => {
            Json(json!({"data": {"group": name, "authority_parent": parent}})).into_response()
        }
        Err(why) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, why.to_string())
        }
    }
}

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
            phoenix_api_kernel::api_error(StatusCode::CONFLICT, why.to_string())
        }
        Err(why) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, why.to_string()),
    }
}
