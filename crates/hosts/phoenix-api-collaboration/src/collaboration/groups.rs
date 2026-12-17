use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::{
    GroupActivityRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow, GroupMessageRow,
    GroupPresenceRow, GroupRow, GroupRuleRow,
};

use phoenix_api_kernel::{AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/groups", get(list_groups).post(create_group))
        .route("/api/groups/tree", get(group_tree))
        .route("/api/groups/by-project/{project_id}", get(list_by_project))
        .route("/api/groups/mentions/preview", post(preview_mentions))
        .route("/api/groups/{name}", get(get_group).delete(delete_group))
        .route(
            "/api/groups/{name}/lifecycle",
            put(update_lifecycle).patch(update_lifecycle),
        )
        .route(
            "/api/groups/{name}/profile",
            get(get_profile).patch(update_profile),
        )
        .route("/api/groups/{name}/roster", get(get_roster))
        .route(
            "/api/groups/{name}/members",
            get(list_members).post(add_member),
        )
        .route(
            "/api/groups/{name}/members/{bot_name}",
            delete(remove_member),
        )
        .route(
            "/api/groups/{name}/members/{bot_name}/exclude",
            post(exclude_member),
        )
        .route(
            "/api/groups/{name}/messages",
            get(list_messages).post(post_message),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}",
            patch(edit_message).delete(delete_message),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/reactions",
            post(add_reaction),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/pin",
            post(pin_message).delete(unpin_message),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/read",
            post(mark_read),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/readers",
            get(message_readers),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/thread",
            get(message_thread),
        )
        .route(
            "/api/groups/{name}/messages/{message_id}/forward",
            post(forward_message),
        )
        .route("/api/groups/{name}/pinned", get(pinned_messages))
        .route("/api/groups/{name}/unread", get(unread_count))
        .route("/api/groups/{name}/threads", get(list_threads))
        .route(
            "/api/groups/{name}/typing",
            get(get_typing).post(set_typing),
        )
        .route(
            "/api/groups/{name}/stream",
            get(crate::collaboration::live::room_stream),
        )
        .route(
            "/api/groups/{name}/polls",
            get(list_polls).post(create_poll),
        )
        .route(
            "/api/groups/{name}/polls/{poll_id}/vote",
            post(vote_poll),
        )
        .route(
            "/api/groups/{name}/polls/{poll_id}/close",
            post(close_poll),
        )
        .route("/api/groups/{name}/mode", put(set_room_mode))
        .route("/api/groups/{name}/escalate", post(escalate_room))
        .route(
            "/api/groups/{name}/messages/{message_id}/pin-link",
            post(pin_message_link),
        )
        .route("/api/groups/templates", get(list_room_templates))
        .route("/api/groups/from-template", post(create_from_template))
        .route("/api/groups/{name}/presence", get(list_presence))
        .route("/api/groups/{name}/activity", get(list_activity))
        .route(
            "/api/groups/{name}/activity/{bot_name}",
            get(activity_for_bot),
        )
        .route("/api/groups/{name}/activity/heartbeat", post(heartbeat))
        .route("/api/groups/{name}/activity/reconcile", post(reconcile))
        .route("/api/groups/{name}/attendance", get(attendance))
        .route("/api/groups/{name}/roll_call", get(roll_call))
        .route(
            "/api/groups/{name}/claims",
            get(list_claims).post(claim_resource),
        )
        .route(
            "/api/groups/{name}/claims/{claim_id}",
            delete(release_claim),
        )
        .route(
            "/api/groups/{name}/claims/{claim_id}/reclaim",
            post(reclaim_claim_resource),
        )
        .route(
            "/api/groups/{name}/rules",
            get(list_rules).post(create_rule),
        )
        .route("/api/groups/{name}/rules/preview", get(preview_rules))
        .route("/api/groups/{name}/rules/{rule_id}", delete(delete_rule))
        .route(
            "/api/groups/{name}/links",
            get(list_links).post(create_link),
        )
        .route("/api/groups/{name}/links/reorder", patch(reorder_links))
        .route("/api/groups/{name}/links/{link_id}", delete(delete_link))
        .route(
            "/api/groups/{name}/goals",
            get(list_goals).post(create_goal),
        )
        .route(
            "/api/groups/{name}/goals/{goal_id}",
            put(update_goal_state).patch(update_goal_state),
        )
        .route("/api/groups/{name}/children", get(children))
        .route("/api/groups/{name}/descendants", get(descendants))
        .route("/api/groups/{name}/ancestors", get(ancestors))
        .route("/api/groups/{name}/clone", post(clone_group))
        .route("/api/groups/{name}/move", post(move_group))
        .route("/api/groups/{name}/promote", post(promote_group))
        .route("/api/groups/{name}/subgroups", post(create_subgroup))
        .route(
            "/api/groups/{name}/policy",
            get(get_policy).put(set_policy).patch(set_policy),
        )
        .route(
            "/api/groups/{name}/project-link",
            get(get_project_link)
                .post(set_project_link)
                .delete(clear_project_link),
        )
        .route("/api/groups/{name}/events", get(list_events))
        .route("/api/groups/{name}/search", get(search))
}

#[derive(Debug, Deserialize)]
pub struct CreateGroup {
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct AddMember {
    pub bot_name: String,
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ClaimResource {
    pub resource: String,
    #[serde(default)]
    pub purpose: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PostMessage {
    pub content: String,
    #[serde(default, alias = "recipient", alias = "to")]
    pub to_bot: Option<String>,
    #[serde(default, alias = "intent")]
    pub kind: Option<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
    #[serde(default, alias = "sender", alias = "from")]
    pub from_bot: Option<String>,
    #[serde(default)]
    pub metadata: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct EditMessage {
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct Reaction {
    pub reaction: String,
    #[serde(default)]
    pub bot_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Claim {
    pub resource: String,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TypingRequest {
    pub bot_name: String,
    #[serde(default = "default_true")]
    pub is_typing: bool,
}

static GROUP_TYPING: OnceLock<Mutex<HashMap<(String, String), chrono::DateTime<chrono::Utc>>>> =
    OnceLock::new();
const TYPING_TTL_SECONDS: i64 = 60;

#[derive(Debug, Deserialize)]
pub struct CreateRule {
    pub kind: String,
    pub pattern: String,
    pub action: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct ReorderLinks {
    pub link_ids: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct CreateLink {
    #[serde(default)]
    pub target: Option<String>,
    // The UI's "Add link" form collects an arbitrary label + URL rather than
    // a group name. Accept that shape and store the URL as the target id.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateGoal {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub owner_bot: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Heartbeat {
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListGroupsQuery {
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct MessagesQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ActivityQuery {
    #[serde(default)]
    pub bot: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}


async fn list_groups(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListGroupsQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let parent = match query.parent.as_deref() {
        Some(name) if !name.is_empty() => match state.groups().get_group_by_name_for_owner(name, &owner).await {
            Ok(Some(group)) => Some(group.id),
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "parent group not found"),
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        _ => None,
    };
    // Fetch this owner's rooms and apply the same root/child filter the
    // removed unscoped `list_groups` used to apply in its query.
    let fetch = limit.saturating_mul(4).clamp(1, 10_000);
    let groups = match state.groups().list_groups_for_owner(&owner, fetch).await {
        Ok(groups) => groups,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let groups: Vec<_> = groups
        .into_iter()
        .filter(|group| match parent.as_deref() {
            Some(id) => group.parent_id.as_deref() == Some(id),
            None => group.parent_id.is_none(),
        })
        .take(limit)
        .collect();
    let mut list = Vec::new();
    for group in &groups {
        list.push(group_list_row(&state, group).await);
    }
    Json(group_list_envelope(list)).into_response()
}

async fn create_group(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateGroup>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the group name must be 1-128 bytes",
        );
    }
    let parent_id = match body.parent.as_deref() {
        Some(parent) if !parent.is_empty() => {
            match state.groups().get_group_by_name_for_owner(parent, &owner).await {
                Ok(Some(group)) => Some(group.id),
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "parent group not found"),
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
                }
            }
        }
        _ => None,
    };
    let group = GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: name.to_string(),
        parent_id,
        project_id: body.project_id.clone(),
        description: body.description.clone(),
        state: "active".into(),
        policy: "{}".into(),
        owner_id: Some(owner),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    if let Err(error) = state.groups().insert_group(&group).await {
        let message = error.to_string();
        let status = if message.contains("already exists") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        return api_error(status, &message);
    }
    for member in &body.members {
        if let Err(error) = state
            .groups()
            .add_group_member(&group.id, member, None)
            .await
        {
            tracing::warn!(%error, bot = member, "failed to add a group member");
        }
    }
    (StatusCode::CREATED, Json(group_json(&group))).into_response()
}

async fn get_group(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let member_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    let messages = state
        .groups()
        .list_group_messages(&group.id, 100)
        .await
        .unwrap_or_default();
    let message_views: Vec<Value> = messages.iter().map(message_json).collect();
    let mut obj = group_json(&group);
    if let Value::Object(ref mut map) = obj {
        map.insert("members".into(), json!(member_names));
        map.insert("status".into(), json!(group.state));
        map.insert("messages".into(), json!(message_views.clone()));
        map.insert("recent_messages".into(), json!(message_views.clone()));
        map.insert("message_count".into(), json!(message_views.len()));
    }
    Json(obj).into_response()
}

async fn delete_group(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().delete_group(&group.id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn group_tree(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    match state.groups().list_groups_for_owner(&owner, 1000).await {
        Ok(groups) => {
            let mut nodes = Vec::new();
            for group in &groups {
                if group.parent_id.is_none() {
                    nodes.push(node_json(&state, group, &owner).await);
                }
            }
            Json(json!({"data": nodes})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_by_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Response {
    match state.groups().list_groups_by_project(&project_id).await {
        Ok(groups) => {
            let mut list = Vec::new();
            for group in &groups {
                list.push(group_list_row(&state, group).await);
            }
            Json(group_list_envelope(list)).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// One room row as every collection endpoint publishes it: the stored group
/// plus the member names and lifecycle status the room panels read.
///
/// `GET /api/groups` and `GET /api/groups/by-project/{project_id}` answer the
/// same question at different scopes, so they must publish the same row shape.
/// A second mapping for the project-scoped list is how the Messages tab ended
/// up asking for `rooms` from an endpoint that only ever sent bare `data`.
async fn group_list_row(state: &AppState, group: &GroupRow) -> Value {
    let mut obj = group_json(group);
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let member_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    if let Value::Object(ref mut map) = obj {
        map.insert("members".into(), json!(member_names));
        map.insert("status".into(), json!(group.state));
    }
    obj
}

/// The room-list envelope shared by `GET /api/groups` and
/// `GET /api/groups/by-project/{project_id}`.
///
/// `rooms` is the canonical key; `groups` and `data` stay as aliases for
/// clients that read those names. `count` always matches the array, including
/// zero, so an empty list is an answer and never "unreadable".
fn group_list_envelope(rows: Vec<Value>) -> Value {
    let count = rows.len();
    json!({
        "rooms": rows.clone(),
        "groups": rows.clone(),
        "data": rows,
        "count": count,
    })
}

async fn update_lifecycle(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let requested = body.get("state").and_then(Value::as_str).unwrap_or("");
    if !matches!(requested, "active" | "paused" | "archived") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "state must be active, paused or archived",
        );
    }
    match state
        .groups()
        .update_group(&group.id, None, None, None, Some(requested))
        .await
    {
        Ok(true) => Json(json!({"id": group.id, "state": requested})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_profile(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    Json(json!({
        "id": group.id,
        "name": group.name,
        "description": group.description,
        "state": group.state,
        "parent_id": group.parent_id,
        "project_id": group.project_id,
        "member_count": members.len(),
        "created_at": group.created_at,
    }))
    .into_response()
}

async fn update_profile(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let new_name = body.get("name").and_then(Value::as_str);
    let description = body.get("description").and_then(Value::as_str);
    match state
        .groups()
        .update_group(&group.id, new_name, description, None, None)
        .await
    {
        Ok(true) => Json(json!({"id": group.id, "updated": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_roster(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let presence = state
        .groups()
        .list_group_presence(&group.id)
        .await
        .unwrap_or_default();
    let direct_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    let data = members
        .iter()
        .map(|member| {
            let status = presence
                .iter()
                .find(|entry| entry.bot_name == member.bot_name)
                .map(|entry| entry.status.clone())
                .unwrap_or_else(|| "offline".into());
            json!({
                "name": member.bot_name,
                "bot_name": member.bot_name,
                "role": member.role,
                "state": member.state,
                "status": member.state,
                "presence": status,
                "source": "registry",
                "joined_at": member.joined_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({
        "room_id": group.id,
        "room": group.name,
        "direct": direct_names.clone(),
        "rule_matched": Vec::<String>::new(),
        "inherited": Vec::<String>::new(),
        "inherited_from": json!({}),
        "rule_sources": json!({}),
        "effective": direct_names,
        "excluded": Vec::<String>::new(),
        "data": data,
        "scope": json!({ "room_id": group.id, "parent": group.parent_id, "children": Vec::<String>::new() }),
        "rules": Vec::<Value>::new(),
    })).into_response()
}

async fn list_members(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_members(&group.id).await {
        Ok(members) => {
            let member_views: Vec<Value> = members.iter().map(member_json).collect();
            Json(json!({
                "members": member_views.clone(),
                "data": member_views,
                "count": members.len(),
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn add_member(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<AddMember>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if body.bot_name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the bot name must not be empty");
    }
    match state
        .groups()
        .add_group_member(&group.id, body.bot_name.trim(), body.role.as_deref())
        .await
    {
        Ok(()) => {
            crate::collaboration::live::publish_group_event(
                &group,
                "members",
                &body.bot_name,
                json!({ "added": body.bot_name }),
            );
            (StatusCode::CREATED, Json(json!({"added": body.bot_name}))).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn remove_member(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, bot_name)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .remove_group_member(&group.id, &bot_name)
        .await
    {
        Ok(true) => {
            crate::collaboration::live::publish_group_event(
                &group,
                "members",
                "operator",
                json!({ "removed": bot_name }),
            );
            (StatusCode::NO_CONTENT).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "member not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn exclude_member(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, bot_name)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .exclude_group_member(&group.id, &bot_name)
        .await
    {
        Ok(true) => Json(json!({"excluded": bot_name})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "member not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn reclaim_claim_resource(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
    Json(body): Json<ClaimResource>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .claim_resource(&group.id, &claim_id, &body.resource)
        .await
    {
        Ok(true) => Json(json!({"claimed": body.resource})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "claim not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Query(query): Query<MessagesQuery>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    match state.groups().list_group_messages(&group.id, limit).await {
        Ok(messages) => {
            let message_views: Vec<Value> = messages.iter().map(message_json).collect();
            Json(json!({
                "messages": message_views.clone(),
                "data": message_views,
                "count": messages.len()
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_threads(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let messages = match state.groups().list_group_messages(&group.id, 1_000).await {
        Ok(messages) => messages,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut replies = HashMap::<String, usize>::new();
    for message in &messages {
        if let Some(root_id) = message.reply_to.as_deref() {
            *replies.entry(root_id.to_owned()).or_default() += 1;
        }
    }
    let threads = messages
        .iter()
        .filter_map(|message| {
            let reply_count = replies.get(&message.id).copied().unwrap_or_default();
            (message.reply_to.is_none() && reply_count > 0).then(|| {
                let mut value = message_json(message);
                value["reply_count"] = json!(reply_count);
                value
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"room": group.name, "threads": threads, "count": threads.len()})).into_response()
}

async fn post_message(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<PostMessage>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let content = body.content.trim();
    if content.is_empty() || content.len() > 16_000 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the message must be non-empty and at most 16 KiB",
        );
    }
    let from_bot = body.from_bot.clone().unwrap_or_else(|| "operator".into());
    // "system" marks host-authored acknowledgements; a client must not be
    // able to impersonate it.
    if from_bot == "system" {
        return api_error(StatusCode::FORBIDDEN, "the system identity is reserved");
    }
    if room_is_broadcast(&group.policy) && !room_is_broadcast_allowed(&state, &group.id, &from_bot).await {
        return api_error(
            StatusCode::FORBIDDEN,
            "this room is in broadcast mode: only the operator and lead members may post",
        );
    }
    if let Some(to_bot) = body.to_bot.as_deref() {
        if !state
            .groups()
            .is_group_member(&group.id, to_bot)
            .await
            .unwrap_or(false)
        {
            return api_error(
                StatusCode::FORBIDDEN,
                "the recipient is not an active member of this group",
            );
        }
    }
    let message = GroupMessageRow {
        id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        from_bot,
        to_bot: body.to_bot.clone(),
        kind: body.kind.clone().unwrap_or_else(|| "note".into()),
        content: content.to_string(),
        payload: "{}".into(),
        correlation_id: body.correlation_id.clone(),
        reply_to: body.reply_to.clone(),
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.groups().insert_group_message(&message).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = state
        .groups()
        .append_group_event(&GroupEventRow {
            id: format!("gevt_{}", uuid::Uuid::now_v7().simple()),
            group_id: group.id.clone(),
            seq: 0,
            kind: "message.posted".into(),
            actor: Some(message.from_bot.clone()),
            message: Some(message.content.clone()),
            payload: "{}".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;

    let mut next_speakers = Vec::new();
    for word in content.split_whitespace() {
        if let Some(candidate) = word.strip_prefix('@') {
            let clean =
                candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
            if !clean.is_empty() && !next_speakers.contains(&clean.to_string()) {
                next_speakers.push(clean.to_string());
            }
        }
    }
    // One member read serves both the routing fallback and the turn dispatch.
    // A failed read must not silently look like an empty room.
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => {
            tracing::warn!(%error, group = %group.id, "could not list group members for mention routing");
            Vec::new()
        }
    };
    if next_speakers.is_empty() {
        let policy: Value = serde_json::from_str(&group.policy).unwrap_or_else(|_| json!({}));
        let routing = policy
            .get("routing")
            .and_then(Value::as_str)
            .unwrap_or("auto")
            .to_string();
        let candidates: Vec<String> = members
            .iter()
            .filter(|m| m.bot_name != message.from_bot)
            .map(|m| m.bot_name.clone())
            .collect();
        match routing.as_str() {
            "lead" => {
                if let Some(lead) = candidates.iter().find(|name| {
                    members.iter().any(|m| {
                        &m.bot_name == *name
                            && m.role
                                .as_deref()
                                .map(|role| matches!(role, "lead" | "admin" | "operator" | "owner"))
                                .unwrap_or(false)
                    })
                }) {
                    next_speakers.push(lead.clone());
                }
            }
            "everyone" => {
                for name in candidates.iter().take(6) {
                    next_speakers.push(name.clone());
                }
            }
            _ => {
                if let Some(first) = candidates.first() {
                    next_speakers.push(first.clone());
                }
            }
        }
    }
    if next_speakers.len() > 3 {
        next_speakers.truncate(3);
    }

    let silence_requested = ["[SILENT]", "NO_REPLY"]
        .iter()
        .any(|token| content.to_uppercase().contains(token));
    if !silence_requested && (message.from_bot == "operator" || message.from_bot == "user") {
        for bot_target in &next_speakers {
            // The acknowledgement has its own ledger namespace: it is not a
            // bot reply, so it must never consume the reply admission of the
            // real bot for the same `(group, source message, bot)`.
            let ack_key = system_ack_admission_key(&group.id, &message.id, bot_target);
            // The ledger read in `admit_system_ack` is not atomic; the
            // in-process claim makes check-and-write exclusive.
            if !claim_admission(&ack_key) {
                continue;
            }
            if let Err(error) =
                admit_system_ack(&state, &group, &message, bot_target, &ack_key).await
            {
                tracing::warn!(%error, group = %group.id, "could not admit the system acknowledgement");
            }
            release_admission(&ack_key);
        }
        // An explicit mention is real work: queue one durable turn per active
        // member. Messages without a mention keep the acknowledgement-only
        // behavior and never spend tokens.
        enqueue_group_bot_turns(&state, &group, &message, &members, &owner).await;
    }

    crate::collaboration::live::publish_group_event(
        &group,
        "message",
        &message.from_bot,
        json!({ "id": message.id, "content": message.content, "kind": message.kind, "reply_to": message.reply_to }),
    );

    (
        StatusCode::CREATED,
        Json(json!({
            "message": message_json(&message),
            "next_speakers": next_speakers
        })),
    )
        .into_response()
}

fn room_is_broadcast(policy: &str) -> bool {
    serde_json::from_str::<Value>(policy)
        .ok()
        .and_then(|policy| policy.get("mode").and_then(Value::as_str).map(str::to_owned))
        .as_deref()
        == Some("broadcast")
}

async fn room_is_broadcast_allowed(state: &AppState, group_id: &str, who: &str) -> bool {
    if matches!(who, "operator" | "user" | "human" | "system") {
        return true;
    }
    match state.groups().list_group_members(group_id).await {
        Ok(members) => members
            .iter()
            .any(|member| {
                member.bot_name == who
                    && member
                        .role
                        .as_deref()
                        .map(|role| {
                            matches!(role, "lead" | "admin" | "operator" | "owner")
                        })
                        .unwrap_or(false)
            }),
        Err(_) => false,
    }
}

/// Ledger prefix shared with `phoenix_messages::REPLY_ADMISSION_KEY_PREFIX`:
/// one bot reply is admitted per `(group, source message, bot)`. Keep in sync
/// with `phoenix-messages/src/domain/reply.rs`.
const REPLY_ADMISSION_KEY_PREFIX: &str = "plugin.bot_reply.admission.v1:";

/// Ledger prefix for host-authored acknowledgements.
///
/// Deliberately separate from the reply admission: an acknowledgement is not a
/// reply, and claiming the reply key would make the real bot reply look like a
/// duplicate even though it never ran.
const SYSTEM_ACK_ADMISSION_KEY_PREFIX: &str = "plugin.system_ack.admission.v1:";

fn bot_reply_admission_key(group_id: &str, message_id: &str, bot_target: &str) -> String {
    format!("{REPLY_ADMISSION_KEY_PREFIX}{group_id}:{message_id}:{bot_target}")
}

fn system_ack_admission_key(group_id: &str, message_id: &str, bot_target: &str) -> String {
    format!("{SYSTEM_ACK_ADMISSION_KEY_PREFIX}{group_id}:{message_id}:{bot_target}")
}

/// Deterministic message id for an admission ledger key: a replay writes the
/// same row. For reply keys this is identical to
/// `BotReplyAdmission::reply_id` in `phoenix-messages`.
fn admission_message_id(admission_key: &str) -> String {
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, admission_key.as_bytes());
    format!("reply_{}", id.simple())
}

/// In-process claims for admission ledger keys.
///
/// The durable ledger is read and then written, so two concurrent admissions
/// could both pass the read. This exclusive claim closes that race inside the
/// server process - the only process that runs the room hub. The durable
/// ledger plus the deterministic message id keep replays idempotent across
/// restarts.
fn admission_claims() -> &'static Mutex<HashSet<String>> {
    static CLAIMS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    CLAIMS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn claim_admission(key: &str) -> bool {
    match admission_claims().lock() {
        Ok(mut claims) => claims.insert(key.to_owned()),
        Err(poisoned) => poisoned.into_inner().insert(key.to_owned()),
    }
}

fn release_admission(key: &str) {
    match admission_claims().lock() {
        Ok(mut claims) => {
            claims.remove(key);
        }
        Err(poisoned) => {
            poisoned.into_inner().remove(key);
        }
    }
}

/// Insert the system acknowledgement for one bot target at most once.
///
/// The caller holds the in-process claim for `ack_key`.
async fn admit_system_ack(
    state: &AppState,
    group: &GroupRow,
    source: &GroupMessageRow,
    bot_target: &str,
    ack_key: &str,
) -> phoenix_core::Result<()> {
    if state.store.kv_get(ack_key).await?.is_some() {
        return Ok(());
    }
    let reply_id = admission_message_id(ack_key);
    let reply = GroupMessageRow {
        id: reply_id.clone(),
        group_id: group.id.clone(),
        // The acknowledgement is system-authored: no bot identity is
        // fabricated without a model turn behind it.
        from_bot: "system".into(),
        to_bot: Some(source.from_bot.clone()),
        kind: "system_ack".into(),
        content: format!(
            "@{} Acknowledged by @{}. Inspecting group context in #{} and standing by.",
            source.from_bot, bot_target, group.name
        ),
        payload: json!({ "system": true, "acknowledged_by": bot_target }).to_string(),
        correlation_id: source.correlation_id.clone(),
        reply_to: Some(source.id.clone()),
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    // Persist the key before the acknowledgement. A crash between the two
    // steps leaves the acknowledgement claimed but unwritten: a retry is
    // refused instead of duplicating it, and the deterministic id means a
    // manual replay writes the same row.
    state.store.kv_set(ack_key, &reply_id).await?;
    if let Err(error) = state.groups().insert_group_message(&reply).await {
        // Only the claim holder can have written this key; release it only
        // while it still holds this acknowledgement's id.
        match state.store.kv_get(ack_key).await {
            Ok(Some(claimed)) if claimed == reply_id => {
                if let Err(release_error) = state.store.kv_del(ack_key).await {
                    tracing::warn!(%release_error, "could not release the system acknowledgement admission");
                }
            }
            Ok(_) => {}
            Err(ledger_error) => {
                tracing::warn!(%ledger_error, "could not verify the system acknowledgement admission before release");
            }
        }
        return Err(error);
    }
    if let Err(error) = state
        .groups()
        .append_group_event(&GroupEventRow {
            id: format!("gevt_{}", uuid::Uuid::now_v7().simple()),
            group_id: group.id.clone(),
            seq: 0,
            kind: "message.posted".into(),
            actor: Some(reply.from_bot.clone()),
            message: Some(reply.content.clone()),
            payload: "{}".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
    {
        tracing::warn!(%error, group = %group.id, "could not append the system acknowledgement event");
    }
    crate::collaboration::live::publish_group_event(
        group,
        "message",
        &reply.from_bot,
        json!({ "id": reply.id, "content": reply.content, "kind": reply.kind, "reply_to": reply.reply_to }),
    );
    Ok(())
}

/// Queue one durable bot turn per mentioned active member.
///
/// The record id is deterministic (`{message id}:{bot}`), so a duplicate
/// mention or a replayed request cannot queue a second turn. The reply itself
/// is admitted exactly once under the real reply namespace by the managed
/// runner; this function never spends tokens.
async fn enqueue_group_bot_turns(
    state: &AppState,
    group: &GroupRow,
    message: &GroupMessageRow,
    members: &[GroupMemberRow],
    owner: &str,
) {
    let Some(ledger) = state.capability_ledger.as_ref() else {
        return;
    };
    let ledger = ledger.scoped_to(owner);
    let active = members
        .iter()
        .filter(|member| member.state == "active")
        .map(|member| member.bot_name.as_str())
        .collect::<Vec<_>>();
    let mut targets: Vec<String> = Vec::new();
    for word in message.content.split_whitespace() {
        let Some(candidate) = word.strip_prefix('@') else {
            continue;
        };
        let clean = candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
        if clean.is_empty() {
            continue;
        }
        let Some(member) = active
            .iter()
            .find(|member| member.eq_ignore_ascii_case(clean))
        else {
            continue;
        };
        if targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(member))
        {
            continue;
        }
        // The bot identity is the normalized lowercase name used by the bot
        // repository; the room member row may keep another casing.
        targets.push(member.to_ascii_lowercase());
    }
    for (rank, bot) in targets.into_iter().enumerate() {
        let admission_key = bot_reply_admission_key(&group.id, &message.id, &bot);
        let record_id = format!("{}:{}", message.id, bot);
        // Schema consumed by `phoenix_groupchat::bot_turns::BotTurn::from_body`;
        // keep the two crates in sync (the plugin cannot be a dependency of
        // this host route crate).
        let body = json!({
            "kind": "bot_turn",
            "run_id": record_id,
            "objective": format!("@{bot} answers @{} in #{}", message.from_bot, group.name),
            "group_id": group.id.clone(),
            "group": group.name.clone(),
            "message_id": message.id.clone(),
            "bot": bot.clone(),
            "admission_key": admission_key,
            "rank": rank,
            "created_at": chrono::Utc::now().to_rfc3339(),
        });
        match ledger
            .put("group_run", &record_id, "queued", body, Some(0))
            .await
        {
            Ok(_) => tracing::info!(
                group = %group.id,
                message = %message.id,
                bot = %bot,
                rank,
                "queued a durable group bot turn"
            ),
            // The deterministic record already exists: a duplicate mention or
            // an enqueue replay is a no-op, not an error.
            Err(PhoenixError::Conflict(_)) => {}
            Err(error) => tracing::warn!(
                %error,
                group = %group.id,
                bot = %bot,
                "could not queue the group bot turn"
            ),
        }
    }
}

async fn edit_message(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<EditMessage>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let content = body.content.trim();
    if content.is_empty() {
        return api_error(
            StatusCode::CONFLICT,
            "edited message content must not be empty",
        );
    }
    // No bot identity is supplied by this request: `None` keeps the owner
    // check without inventing a group member.
    let existing = match state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => message,
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "message not found in this group"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    match state
        .groups()
        .update_group_message_content_for_owner(&existing.id, content, &owner, None)
        .await
    {
        Ok(true) => match state
            .groups()
            .get_group_message_for_owner(&existing.id, &owner, None)
            .await
        {
            Ok(Some(message)) => {
                crate::collaboration::live::publish_group_event(
                    &group,
                    "edited",
                    &message.from_bot,
                    json!({ "id": message.id, "content": message.content }),
                );
                Json(json!({"message": message_json(&message)})).into_response()
            }
            Ok(None) => api_error(StatusCode::NOT_FOUND, "message not found"),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        Ok(false) => api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn delete_message(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => {
            match state
                .groups()
                .delete_group_message_for_owner(&message_id, &owner, None)
                .await
            {
                Ok(true) => {
                    crate::collaboration::live::publish_group_event(
                        &group,
                        "deleted",
                        "operator",
                        json!({ "id": message_id }),
                    );
                    (StatusCode::NO_CONTENT).into_response()
                }
                Ok(false) => api_error(StatusCode::NOT_FOUND, "message not found"),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
            }
        }
        Ok(_) => api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn add_reaction(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<Reaction>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    // Only a bot named by the caller is treated as an authenticated member;
    // otherwise enforce owner scoping without claiming a membership.
    let acting_bot = body.bot_name.as_deref();
    match state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, acting_bot)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    let bot_name = body.bot_name.clone().unwrap_or_else(|| "operator".into());
    if let Err(error) = state
        .groups()
        .react_to_group_message(&message_id, &bot_name, body.reaction.trim())
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "reaction",
        &bot_name,
        json!({ "id": message_id, "reaction": body.reaction.trim() }),
    );
    (StatusCode::CREATED, Json(json!({"reacted": true}))).into_response()
}

async fn pin_message(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    set_pinned(&state, &name, &message_id, true, &owner).await
}

async fn unpin_message(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    set_pinned(&state, &name, &message_id, false, &owner).await
}

async fn set_pinned(
    state: &AppState,
    name: &str,
    message_id: &str,
    pinned: bool,
    owner: &str,
) -> Response {
    let group = match resolve(&state, &name, owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .get_group_message_for_owner(message_id, owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    match state
        .groups()
        .update_group_message_for_owner(message_id, None, Some(pinned), None, owner, None)
        .await
    {
        Ok(true) => {
            crate::collaboration::live::publish_group_event(
                &group,
                if pinned { "pinned" } else { "unpinned" },
                "operator",
                json!({ "id": message_id }),
            );
            Json(json!({"pinned": pinned})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn mark_read(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => {}
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "message not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    let now = chrono::Utc::now().to_rfc3339();
    if let Err(error) = state
        .groups()
        .update_group_message_for_owner(
            &message_id,
            Some("read"),
            None,
            Some(Some(now.clone())),
            &owner,
            None,
        )
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = state
        .groups()
        .mark_group_message_read(&message_id, "operator")
        .await;
    Json(json!({"read": true, "at": now})).into_response()
}

async fn message_readers(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if let Ok(Some(message)) = state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
    {
        if message.group_id != group.id {
            return api_error(StatusCode::NOT_FOUND, "message not found");
        }
    }
    match state.groups().group_message_readers(&message_id).await {
        Ok(readers) => Json(json!({"data": readers})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn message_thread(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let messages = state
        .groups()
        .list_group_messages(&group.id, 1000)
        .await
        .unwrap_or_default();
    let mut thread = Vec::new();
    let mut frontier = vec![message_id.clone()];
    while let Some(id) = frontier.pop() {
        for message in &messages {
            if message.reply_to.as_deref() == Some(id.as_str()) {
                frontier.push(message.id.clone());
                thread.push(message_json(&message));
            }
        }
    }
    Json(json!({"data": thread})).into_response()
}

async fn forward_message(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let Some(original) = state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "message not found");
    };
    if original.group_id != group.id {
        return api_error(StatusCode::NOT_FOUND, "message not found");
    }
    let target = body
        .get("to_group")
        .and_then(Value::as_str)
        .map(str::to_string);
    let to_bot = body
        .get("to_bot")
        .and_then(Value::as_str)
        .map(str::to_string);
    let forwarded = GroupMessageRow {
        id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        from_bot: original.from_bot.clone(),
        to_bot,
        kind: "note".into(),
        content: original.content.clone(),
        payload: json!({"forwarded_from": original.id}).to_string(),
        correlation_id: original.correlation_id.clone(),
        reply_to: None,
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.groups().insert_group_message(&forwarded).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    if let Some(target_name) = target {
        // Secondary name lookup: keep the forward target inside the caller's
        // owner scope instead of resolving a same-named group from another tenant.
        if let Ok(Some(target_group)) = state
            .groups()
            .get_group_by_name_for_owner(&target_name, &owner)
            .await
        {
            let copy = GroupMessageRow {
                id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
                group_id: target_group.id.clone(),
                from_bot: forwarded.from_bot.clone(),
                to_bot: forwarded.to_bot.clone(),
                kind: "note".into(),
                content: forwarded.content.clone(),
                payload: json!({"forwarded_from": original.id}).to_string(),
                correlation_id: forwarded.correlation_id.clone(),
                reply_to: None,
                status: "unread".into(),
                pinned: false,
                read_at: None,
                acked_at: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            let _ = state.groups().insert_group_message(&copy).await;
        }
    }
    (StatusCode::CREATED, Json(message_json(&forwarded))).into_response()
}

async fn pinned_messages(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let messages = state
        .groups()
        .list_group_messages(&group.id, 1000)
        .await
        .unwrap_or_default();
    let data = messages
        .iter()
        .filter(|message| message.pinned)
        .map(message_json)
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn unread_count(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let count = state
        .groups()
        .count_group_unread(&group.id, "operator")
        .await
        .unwrap_or(0);
    Json(json!({"unread": count})).into_response()
}

async fn set_typing(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<TypingRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let bot_name = body.bot_name.trim();
    if bot_name.is_empty() || bot_name.len() > 64 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "bot_name must be 1 to 64 characters",
        );
    }
    match state.groups().is_group_member(&group.id, bot_name).await {
        Ok(true) => {}
        Ok(false) => return api_error(StatusCode::FORBIDDEN, "bot is not a member of this group"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    let map = GROUP_TYPING.get_or_init(|| Mutex::new(HashMap::new()));
    let mut indicators = match map.lock() {
        Ok(indicators) => indicators,
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "typing state is unavailable",
            )
        }
    };
    let now = chrono::Utc::now();
    indicators.retain(|_, seen| (now - *seen).num_seconds() < TYPING_TTL_SECONDS);
    let key = (group.id.clone(), bot_name.to_owned());
    if body.is_typing {
        indicators.insert(key, now);
    } else {
        indicators.remove(&key);
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "typing",
        bot_name,
        json!({ "is_typing": body.is_typing }),
    );
    Json(json!({"room": name, "bot_name": bot_name, "is_typing": body.is_typing})).into_response()
}

async fn get_typing(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let map = GROUP_TYPING.get_or_init(|| Mutex::new(HashMap::new()));
    let mut indicators = match map.lock() {
        Ok(indicators) => indicators,
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "typing state is unavailable",
            )
        }
    };
    let now = chrono::Utc::now();
    indicators.retain(|_, seen| (now - *seen).num_seconds() < TYPING_TTL_SECONDS);
    let typing = indicators
        .iter()
        .filter(|((group_id, _), _)| group_id == &group.id)
        .map(|((_, bot_name), seen)| json!({"bot_name": bot_name, "last_seen_at": seen.to_rfc3339()}))
        .collect::<Vec<_>>();
    Json(json!({"room": name, "typing": typing, "count": typing.len()})).into_response()
}

async fn list_presence(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => {
            Json(json!({"data": presence.iter().map(presence_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_activity(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Query(query): Query<ActivityQuery>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let activity = state
        .groups()
        .list_group_activity(&group.id, query.bot.as_deref(), limit)
        .await
        .unwrap_or_default();
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let member_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    let count = member_names.len();
    let agents: Vec<Value> = member_names
        .iter()
        .map(|n| {
            json!({
                "bot_name": n,
                "activity": "idle",
                "detail": "Ready for multi-agent collaboration",
                "tone": "ok",
                "since": Value::Null,
                "run_id": Value::Null,
                "claim_ids": Vec::<String>::new(),
                "held_paths": Vec::<String>::new(),
                "health": "healthy",
                "last_heartbeat_at": Value::Null,
                "attributed_by": "roster_match",
                "evidence": Value::Null,
            })
        })
        .collect();
    Json(json!({
        "room": group.name,
        "agents": agents,
        "count": count,
        "by_activity": { "idle": count },
        "by_tone": { "ok": count },
        "claims": Vec::<Value>::new(),
        "live_claim_count": 0,
        "conflicts": Vec::<Value>::new(),
        "orphaned": Vec::<Value>::new(),
        "members": member_names.clone(),
        "direct_count": count,
        "effective_members": member_names,
        "effective_count": count,
        "data": activity.iter().map(activity_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn activity_for_bot(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, bot_name)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let limit = 100usize;
    match state
        .groups()
        .list_group_activity(&group.id, Some(&bot_name), limit)
        .await
    {
        Ok(activity) => {
            Json(json!({"data": activity.iter().map(activity_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Heartbeat>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let bot_name = body.bot_name.clone().unwrap_or_else(|| "operator".into());
    let status = body.status.clone().unwrap_or_else(|| "online".into());
    if let Err(error) = state
        .groups()
        .set_group_presence(&group.id, &bot_name, &status, body.note.as_deref())
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = state
        .groups()
        .insert_group_activity(&GroupActivityRow {
            id: format!("gact_{}", uuid::Uuid::now_v7().simple()),
            group_id: group.id.clone(),
            bot_name: bot_name.clone(),
            kind: "heartbeat".into(),
            message: body.note.clone(),
            payload: json!({"status": status}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;
    Json(json!({"bot_name": bot_name, "status": status})).into_response()
}

async fn reconcile(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let presence = state
        .groups()
        .list_group_presence(&group.id)
        .await
        .unwrap_or_default();
    let mut offline = Vec::new();
    for member in &members {
        if !presence
            .iter()
            .any(|entry| entry.bot_name == member.bot_name && entry.status != "offline")
        {
            offline.push(member.bot_name.clone());
        }
    }
    Json(json!({"members": members.len(), "offline": offline})).into_response()
}

async fn attendance(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let presence = state
        .groups()
        .list_group_presence(&group.id)
        .await
        .unwrap_or_default();
    let present = members
        .iter()
        .filter(|member| {
            presence
                .iter()
                .any(|entry| entry.bot_name == member.bot_name && entry.status != "offline")
        })
        .count();
    Json(json!({
        "members": members.len(),
        "present": present,
        "absent": members.len().saturating_sub(present),
    }))
    .into_response()
}

async fn roll_call(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default();
    let presence = state
        .groups()
        .list_group_presence(&group.id)
        .await
        .unwrap_or_default();
    let data = members
        .iter()
        .map(|member| {
            let entry = presence
                .iter()
                .find(|entry| entry.bot_name == member.bot_name);
            json!({
                "bot_name": member.bot_name,
                "role": member.role,
                "status": entry.map(|entry| entry.status.clone()).unwrap_or_else(|| "offline".into()),
                "last_seen_at": entry.map(|entry| entry.last_seen_at.clone()),
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn list_claims(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_claims(&group.id).await {
        Ok(claims) => {
            Json(json!({"data": claims.iter().map(claim_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn claim_resource(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Claim>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if body.resource.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the resource must not be empty");
    }
    let bot_name = body.bot_name.clone().unwrap_or_else(|| "operator".into());
    let id = format!("gclm_{}", uuid::Uuid::now_v7().simple());
    if let Err(error) = state
        .groups()
        .claim_group_resource(
            &id,
            &group.id,
            &bot_name,
            body.resource.trim(),
            body.detail.as_deref(),
        )
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (
        StatusCode::CREATED,
        Json(json!({"id": id, "resource": body.resource})),
    )
        .into_response()
}

async fn release_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let claims = state
        .groups()
        .list_group_claims(&group.id)
        .await
        .unwrap_or_default();
    let Some(claim) = claims.into_iter().find(|claim| claim.id == claim_id) else {
        return api_error(StatusCode::NOT_FOUND, "claim not found");
    };
    match state
        .groups()
        .release_group_claim(&group.id, &claim.resource)
        .await
    {
        Ok(true) => Json(json!({"released": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "claim not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_rules(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_rules(&group.id).await {
        Ok(rules) => {
            Json(json!({"data": rules.iter().map(rule_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_rule(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<CreateRule>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if body.pattern.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the pattern must not be empty");
    }
    let rule = GroupRuleRow {
        id: format!("grul_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        kind: body.kind.clone(),
        pattern: body.pattern.clone(),
        action: body.action.clone(),
        enabled: body.enabled,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.groups().insert_group_rule(&rule).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(rule_json(&rule))).into_response()
}

async fn preview_rules(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let rules = state
        .groups()
        .list_group_rules(&group.id)
        .await
        .unwrap_or_default();
    let data = rules
        .iter()
        .map(|rule| {
            json!({
                "id": rule.id,
                "kind": rule.kind,
                "pattern": rule.pattern,
                "action": rule.action,
                "enabled": rule.enabled,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn delete_rule(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, rule_id)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let rules = state
        .groups()
        .list_group_rules(&group.id)
        .await
        .unwrap_or_default();
    if !rules.iter().any(|rule| rule.id == rule_id) {
        return api_error(StatusCode::NOT_FOUND, "rule not found");
    }
    match state.groups().delete_group_rule(&rule_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "rule not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_links(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_links(&group.id).await {
        Ok(links) => {
            Json(json!({"data": links.iter().map(link_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn reorder_links(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ReorderLinks>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if body.link_ids.len() > 1_000 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "at most 1000 links can be reordered",
        );
    }
    match state
        .groups()
        .reorder_group_links(&group.id, &body.link_ids)
        .await
    {
        Ok(links) => Json(json!({
            "room": group.name,
            "links": links.iter().map(link_json).collect::<Vec<_>>(),
            "count": links.len(),
        }))
        .into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_link(
    State(state): State<AppState>,
    Path(name): Path<String>,
    principal: Principal,
    Json(body): Json<CreateLink>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let (target_id, is_url) = match body.target.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(t) => {
            let Some(target) = state
                .groups()
                .get_group_by_name_for_owner(t.trim(), &owner)
                .await
                .ok()
                .flatten()
            else {
                return api_error(StatusCode::NOT_FOUND, "the target group not found");
            };
            if target.id == group.id {
                return api_error(StatusCode::BAD_REQUEST, "a group cannot link to itself");
            }
            (target.id, false)
        }
        None => match body.url.as_deref().filter(|u| !u.trim().is_empty()) {
            Some(u) => (u.trim().to_string(), true),
            None => return api_error(StatusCode::BAD_REQUEST, "a target group or URL is required"),
        },
    };
    let _ = is_url;
    let link = GroupLinkRow {
        id: format!("glnk_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        target_group_id: target_id,
        kind: body.kind.clone().unwrap_or_else(|| "peer".into()),
        position: 0,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.groups().insert_group_link(&link).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(link_json(&link))).into_response()
}

async fn delete_link(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, link_id)): Path<(String, String)>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let links = state
        .groups()
        .list_group_links(&group.id)
        .await
        .unwrap_or_default();
    if !links.iter().any(|link| link.id == link_id) {
        return api_error(StatusCode::NOT_FOUND, "link not found");
    }
    match state.groups().delete_group_link(&link_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "link not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_goals(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_goals(&group.id).await {
        Ok(goals) => {
            Json(json!({"data": goals.iter().map(goal_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<CreateGoal>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if body.title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title must not be empty");
    }
    let goal = GroupGoalRow {
        id: format!("ggoal_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        title: body.title.clone(),
        description: body.description.clone(),
        state: "draft".into(),
        owner_bot: body.owner_bot.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.groups().insert_group_goal(&goal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(goal_json(&goal))).into_response()
}

async fn update_goal_state(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, goal_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let goals = state
        .groups()
        .list_group_goals(&group.id)
        .await
        .unwrap_or_default();
    if !goals.iter().any(|goal| goal.id == goal_id) {
        return api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    let requested = body.get("state").and_then(Value::as_str).unwrap_or("");
    if !matches!(requested, "draft" | "active" | "completed" | "cancelled") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "state must be draft, active, completed or cancelled",
        );
    }
    match state
        .groups()
        .update_group_goal_state(&goal_id, requested)
        .await
    {
        Ok(true) => Json(json!({"id": goal_id, "state": requested})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn children(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    // The owner-scoped listing has no parent filter, so reproduce the root
    // lookup's child filter here.
    match state.groups().list_groups_for_owner(&owner, 1000).await {
        Ok(groups) => {
            let children: Vec<_> = groups
                .into_iter()
                .filter(|child| child.parent_id.as_deref() == Some(group.id.as_str()))
                .collect();
            Json(json!({"data": children.iter().map(group_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn descendants(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().group_descendants(&group.id).await {
        Ok(groups) => {
            Json(json!({"data": groups.iter().map(group_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn ancestors(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().group_ancestors(&group.id).await {
        Ok(groups) => {
            let crumbs: Vec<Value> = groups
                .iter()
                .enumerate()
                .map(|(idx, g)| {
                    json!({
                        "room_id": g.id,
                        "name": g.name,
                        "path": format!("/{}", g.name),
                        "depth": idx,
                        "inherited_count": 0,
                    })
                })
                .collect();
            Json(json!({
                "breadcrumbs": crumbs.clone(),
                "data": crumbs,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn clone_group(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let new_name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}-copy", group.name));
    let clone = GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: new_name.clone(),
        parent_id: group.parent_id.clone(),
        project_id: group.project_id.clone(),
        description: group.description.clone(),
        state: "active".into(),
        policy: group.policy.clone(),
        owner_id: group.owner_id.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    if let Err(error) = state.groups().insert_group(&clone).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    for member in state
        .groups()
        .list_group_members(&group.id)
        .await
        .unwrap_or_default()
    {
        let _ = state
            .groups()
            .add_group_member(&clone.id, &member.bot_name, member.role.as_deref())
            .await;
    }
    (StatusCode::CREATED, Json(group_json(&clone))).into_response()
}

async fn move_group(
    State(state): State<AppState>,
    Path(name): Path<String>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let parent = body
        .get("parent")
        .and_then(Value::as_str)
        .map(str::to_string);
    let parent_id = match parent.as_deref() {
        Some(parent_name) if !parent_name.is_empty() => {
            match state
                .groups()
                .get_group_by_name_for_owner(parent_name, &owner)
                .await
            {
                Ok(Some(parent)) => Some(parent.id),
                Ok(None) => return api_error(StatusCode::NOT_FOUND, "the parent group not found"),
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
                }
            }
        }
        _ => None,
    };
    match state
        .groups()
        .move_group(&group.id, parent_id.as_deref())
        .await
    {
        Ok(true) => Json(json!({"id": group.id, "parent_id": parent_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn promote_group(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let bot_name = body.get("bot_name").and_then(Value::as_str).unwrap_or("");
    if bot_name.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "bot_name is required");
    }
    if !state
        .groups()
        .is_group_member(&group.id, bot_name)
        .await
        .unwrap_or(false)
    {
        return api_error(
            StatusCode::FORBIDDEN,
            "only a member can be promoted to group lead",
        );
    }
    match state
        .groups()
        .add_group_member(&group.id, bot_name, Some("lead"))
        .await
    {
        Ok(()) => Json(json!({"bot_name": bot_name, "role": "lead"})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create_subgroup(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<CreateGroup>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let parent = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let child_name = body.name.trim();
    if child_name.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the group name must not be empty");
    }
    let child = GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: child_name.to_string(),
        parent_id: Some(parent.id.clone()),
        project_id: parent.project_id.clone(),
        description: body.description.clone(),
        state: "active".into(),
        policy: "{}".into(),
        owner_id: parent.owner_id.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    if let Err(error) = state.groups().insert_group(&child).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(group_json(&child))).into_response()
}

async fn get_policy(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    Json(json!({"policy": serde_json::from_str::<Value>(&group.policy).unwrap_or(Value::Null)}))
        .into_response()
}

async fn set_policy(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let policy = body.to_string();
    if policy.len() > 16 * 1024 {
        return api_error(StatusCode::BAD_REQUEST, "the policy must be at most 16 KiB");
    }
    match state
        .groups()
        .update_group(&group.id, None, None, Some(&policy), None)
        .await
    {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_project_link(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    Json(json!({"project_id": group.project_id})).into_response()
}

async fn set_project_link(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let project_id = body.get("project_id").and_then(Value::as_str).unwrap_or("");
    match state
        .groups()
        .set_group_project(&group.id, Some(project_id))
        .await
    {
        Ok(true) => Json(json!({"project_id": project_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn clear_project_link(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().set_group_project(&group.id, None).await {
        Ok(true) => Json(json!({"project_id": Value::Null})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "group not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_events(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match state.groups().list_group_events(&group.id, 500).await {
        Ok(events) => {
            Json(json!({"data": events.iter().map(event_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn search(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Query(query): Query<SearchQuery>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let needle = query.q.trim().to_lowercase();
    if needle.is_empty() {
        return Json(json!({"data": []})).into_response();
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let messages = state
        .groups()
        .list_group_messages(&group.id, 1000)
        .await
        .unwrap_or_default();
    let data = messages
        .iter()
        .filter(|message| message.content.to_lowercase().contains(&needle))
        .take(limit)
        .map(message_json)
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn preview_mentions(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let text = body
        .get("content")
        .or_else(|| body.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let room_name = body
        .get("room_name")
        .or_else(|| body.get("room"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut mentioned = Vec::new();
    let mut targets = Vec::new();
    let mut spans = Vec::new();

    for token in text.split_whitespace() {
        if let Some(candidate) = token.strip_prefix('@') {
            let clean =
                candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
            if !clean.is_empty() && !mentioned.contains(&clean.to_string()) {
                mentioned.push(clean.to_string());
                targets.push(json!({
                    "handle": clean,
                    "target": clean,
                    "kind": "agent"
                }));
                spans.push(json!({
                    "handle": clean,
                    "resolved": true,
                    "start": 0,
                    "end": token.len()
                }));
            }
        }
    }

    let mut next_speakers = mentioned.clone();
    if next_speakers.is_empty() && !room_name.is_empty() {
        // Secondary room lookup must not leak a same-named room from another owner.
        if let Ok(Some(grp)) = state
            .groups()
            .get_group_by_name_for_owner(room_name, &owner)
            .await
        {
            if let Ok(members) = state.groups().list_group_members(&grp.id).await {
                if let Some(first) = members.first() {
                    next_speakers.push(first.bot_name.clone());
                }
            }
        }
    }

    let human_line = if !next_speakers.is_empty() {
        format!(
            "will route to {}",
            next_speakers
                .iter()
                .map(|s| format!("@{}", s))
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        "broadcast to group".to_string()
    };

    Json(json!({
        "text": text,
        "spans": spans,
        "targets": targets,
        "unresolved": Vec::<Value>::new(),
        "resolved_handles": mentioned,
        "ok": true,
        "human_line": human_line,
        "mode": "mention",
        "moderator": Value::Null,
        "next_speakers": next_speakers
    }))
    .into_response()
}

async fn resolve(state: &AppState, name: &str, owner: &str) -> Result<GroupRow, Response> {
    // `{name}` carries either the display name or the immutable room id
    // (`room_id` in the API payload); see `room_lookup`.
    match super::room_lookup::find_group(state, name, owner).await {
        Ok(Some(group)) => Ok(group),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "group not found")),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.to_string(),
        )),
    }
}

async fn node_json(state: &AppState, group: &GroupRow, owner: &str) -> Value {
    let children = state
        .groups()
        .list_groups_for_owner(owner, 1000)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|child| child.parent_id.as_deref() == Some(group.id.as_str()))
        .collect::<Vec<_>>();
    let mut node = group_json(&group);
    node["children"] = json!(children
        .iter()
        .map(|child| group_json(child))
        .collect::<Vec<_>>());
    node
}

fn group_json(group: &GroupRow) -> Value {
    json!({
        "id": group.id,
        "room_id": group.id,
        "name": group.name,
        "parent_id": group.parent_id,
        "project_id": group.project_id,
        "description": group.description,
        "topic": group.description.as_deref().unwrap_or("General Team Collaboration"),
        "state": group.state,
        "status": group.state,
        "mode": "mention",
        "moderator": Value::Null,
        "policy": serde_json::from_str::<Value>(&group.policy).unwrap_or(Value::Null),
        "owner_id": group.owner_id,
        "created_at": group.created_at,
        "updated_at": group.updated_at,
    })
}

fn member_json(member: &GroupMemberRow) -> Value {
    json!({
        "name": member.bot_name,
        "bot_name": member.bot_name,
        "role": member.role,
        "state": member.state,
        "status": member.state,
        "source": "registry",
        "joined_at": member.joined_at,
    })
}

fn message_json(message: &GroupMessageRow) -> Value {
    json!({
        "id": message.id,
        "message_id": message.id,
        "group_id": message.group_id,
        "sender": message.from_bot,
        "sender_name": message.from_bot,
        "author": message.from_bot,
        "bot": message.from_bot,
        "from_bot": message.from_bot,
        "to_bot": message.to_bot,
        "to": message.to_bot,
        "receiver_name": message.to_bot,
        "kind": message.kind,
        "intent": message.kind,
        "content": message.content,
        "text": message.content,
        "payload": serde_json::from_str::<Value>(&message.payload).unwrap_or(Value::Null),
        "correlation_id": message.correlation_id,
        "reply_to": message.reply_to,
        "status": message.status,
        "read": message.status == "read",
        "pinned": message.pinned,
        "read_at": message.read_at,
        "acked_at": message.acked_at,
        "created_at": message.created_at,
        "timestamp": message.created_at,
        "at": message.created_at,
    })
}

fn presence_json(presence: &GroupPresenceRow) -> Value {
    json!({
        "bot_name": presence.bot_name,
        "status": presence.status,
        "note": presence.note,
        "last_seen_at": presence.last_seen_at,
    })
}

fn activity_json(activity: &GroupActivityRow) -> Value {
    json!({
        "id": activity.id,
        "bot_name": activity.bot_name,
        "kind": activity.kind,
        "message": activity.message,
        "payload": serde_json::from_str::<Value>(&activity.payload).unwrap_or(Value::Null),
        "created_at": activity.created_at,
    })
}

fn claim_json(claim: &phoenix_storage_surrealdb::GroupClaimRow) -> Value {
    json!({
        "id": claim.id,
        "bot_name": claim.bot_name,
        "resource": claim.resource,
        "detail": claim.detail,
        "state": claim.state,
        "claimed_at": claim.claimed_at,
        "released_at": claim.released_at,
    })
}

fn rule_json(rule: &GroupRuleRow) -> Value {
    json!({
        "id": rule.id,
        "kind": rule.kind,
        "pattern": rule.pattern,
        "action": rule.action,
        "enabled": rule.enabled,
        "created_at": rule.created_at,
    })
}

fn link_json(link: &GroupLinkRow) -> Value {
    json!({
        "id": link.id,
        "target_group_id": link.target_group_id,
        "kind": link.kind,
        "position": link.position,
        "created_at": link.created_at,
    })
}

fn goal_json(goal: &GroupGoalRow) -> Value {
    json!({
        "id": goal.id,
        "title": goal.title,
        "description": goal.description,
        "state": goal.state,
        "owner_bot": goal.owner_bot,
        "created_at": goal.created_at,
        "updated_at": goal.updated_at,
    })
}

fn event_json(event: &GroupEventRow) -> Value {
    json!({
        "id": event.id,
        "seq": event.seq,
        "kind": event.kind,
        "actor": event.actor,
        "message": event.message,
        "payload": serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null),
        "created_at": event.created_at,
    })
}

use phoenix_api_kernel::api_error_json as api_error;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct RoomPoll {
    id: String,
    room: String,
    question: String,
    options: Vec<String>,
    votes: std::collections::BTreeMap<String, usize>,
    created_by: String,
    created_at: String,
    closed: bool,
}

const POLLS_KEY_PREFIX: &str = "plugin.messages.polls.v1:";

async fn load_polls(state: &AppState, group_id: &str) -> Result<Vec<RoomPoll>, String> {
    match state.store.kv_get(&format!("{POLLS_KEY_PREFIX}{group_id}")).await {
        Ok(Some(raw)) => serde_json::from_str(&raw).map_err(|error| error.to_string()),
        Ok(None) => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}

async fn save_polls(state: &AppState, group_id: &str, polls: &[RoomPoll]) -> Result<(), String> {
    let serialized = serde_json::to_string(polls).map_err(|error| error.to_string())?;
    state
        .store
        .kv_set(&format!("{POLLS_KEY_PREFIX}{group_id}"), &serialized)
        .await
        .map_err(|error| error.to_string())
}

#[derive(Debug, Deserialize)]
struct CreatePoll {
    question: String,
    options: Vec<String>,
    created_by: Option<String>,
}

async fn list_polls(State(state): State<AppState>, principal: Principal, Path(name): Path<String>) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    match load_polls(&state, &group.id).await {
        Ok(polls) => Json(json!({ "polls": polls, "count": polls.len() })).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    }
}

async fn create_poll(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<CreatePoll>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let question = body.question.trim();
    if question.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the poll needs a question");
    }
    let options: Vec<String> = body
        .options
        .iter()
        .map(|option| option.trim().to_string())
        .filter(|option| !option.is_empty())
        .collect();
    if options.len() < 2 {
        return api_error(StatusCode::BAD_REQUEST, "a poll needs at least two options");
    }
    let mut polls = match load_polls(&state, &group.id).await {
        Ok(polls) => polls,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let poll = RoomPoll {
        id: format!("poll_{}", uuid::Uuid::now_v7().simple()),
        room: group.name.clone(),
        question: question.to_string(),
        options,
        votes: Default::default(),
        created_by: body.created_by.unwrap_or_else(|| "operator".into()),
        created_at: chrono::Utc::now().to_rfc3339(),
        closed: false,
    };
    polls.insert(0, poll.clone());
    if polls.len() > 50 {
        polls.truncate(50);
    }
    if let Err(error) = save_polls(&state, &group.id, &polls).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "poll",
        &poll.created_by,
        json!({ "poll_id": poll.id, "question": poll.question, "options": poll.options }),
    );
    (StatusCode::CREATED, Json(json!({ "poll": poll }))).into_response()
}

#[derive(Debug, Deserialize)]
struct VotePoll {
    voter: Option<String>,
    choice: usize,
}

async fn vote_poll(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, poll_id)): Path<(String, String)>,
    Json(body): Json<VotePoll>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let mut polls = match load_polls(&state, &group.id).await {
        Ok(polls) => polls,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let voter = body.voter.clone().unwrap_or_else(|| "operator".into());
    let voted_poll = {
        let Some(poll) = polls.iter_mut().find(|poll| poll.id == poll_id) else {
            return api_error(StatusCode::NOT_FOUND, "poll not found");
        };
        if poll.closed {
            return api_error(StatusCode::CONFLICT, "this poll is closed");
        }
        if body.choice >= poll.options.len() {
            return api_error(StatusCode::BAD_REQUEST, "choice is not one of the options");
        }
        poll.votes.insert(voter.clone(), body.choice);
        poll.clone()
    };
    if let Err(error) = save_polls(&state, &group.id, &polls).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "poll_vote",
        &voter,
        json!({ "poll_id": poll_id, "choice": body.choice }),
    );
    Json(json!({ "poll": voted_poll })).into_response()
}

#[derive(Debug, Deserialize)]
struct ClosePoll {
    actor: Option<String>,
}

async fn close_poll(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, poll_id)): Path<(String, String)>,
    Json(body): Json<ClosePoll>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let mut polls = match load_polls(&state, &group.id).await {
        Ok(polls) => polls,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let closed_poll = {
        let Some(poll) = polls.iter_mut().find(|poll| poll.id == poll_id) else {
            return api_error(StatusCode::NOT_FOUND, "poll not found");
        };
        poll.closed = true;
        poll.clone()
    };
    if let Err(error) = save_polls(&state, &group.id, &polls).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    let actor = body.actor.unwrap_or_else(|| "operator".into());
    crate::collaboration::live::publish_group_event(
        &group,
        "poll_closed",
        &actor,
        json!({ "poll_id": poll_id }),
    );
    Json(json!({ "poll": closed_poll })).into_response()
}

#[derive(Debug, Deserialize)]
struct RoomModeRequest {
    mode: String,
}

async fn set_room_mode(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<RoomModeRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    if !matches!(body.mode.as_str(), "broadcast" | "open") {
        return api_error(StatusCode::BAD_REQUEST, "mode must be 'broadcast' or 'open'");
    }
    let mut policy: Value = serde_json::from_str(&group.policy).unwrap_or_else(|_| json!({}));
    if body.mode == "broadcast" {
        policy["mode"] = json!("broadcast");
    } else {
        if let Some(object) = policy.as_object_mut() {
            object.remove("mode");
        }
    }
    let serialized = policy.to_string();
    if let Err(error) = state
        .groups()
        .update_group(&group.id, None, None, Some(serialized.as_str()), None)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "mode",
        "operator",
        json!({ "mode": body.mode }),
    );
    Json(json!({ "room": group.name, "mode": body.mode })).into_response()
}

#[derive(Debug, Clone, serde::Serialize)]
struct RoomTemplate {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    suggested_members: &'static [&'static str],
    broadcast: bool,
}

const ROOM_TEMPLATES: &[RoomTemplate] = &[
    RoomTemplate {
        key: "ops",
        name: "Ops room",
        description: "Announcements and daily digests for one team. Broadcast: the operator posts, the agents read and act.",
        suggested_members: &[],
        broadcast: true,
    },
    RoomTemplate {
        key: "incident",
        name: "Incident bridge",
        description: "One incident at a time. Blocked cards and escalations land here; the on-call bot claims and coordinates.",
        suggested_members: &["coder", "reviewer"],
        broadcast: false,
    },
    RoomTemplate {
        key: "council",
        name: "Council",
        description: "Deliberation room: proposals, votes, and a recorded decision.",
        suggested_members: &["planner", "reviewer", "researcher"],
        broadcast: false,
    },
    RoomTemplate {
        key: "pipeline",
        name: "Delivery pipeline",
        description: "coder ÃƒÂ¢Ã¢â‚¬Â Ã¢â‚¬â„¢ reviewer ÃƒÂ¢Ã¢â‚¬Â Ã¢â‚¬â„¢ QA handoffs for one project. Card moves mirror here.",
        suggested_members: &["coder", "reviewer", "qa"],
        broadcast: false,
    },
];

async fn list_room_templates() -> Response {
    Json(json!({ "templates": ROOM_TEMPLATES, "count": ROOM_TEMPLATES.len() })).into_response()
}

#[derive(Debug, Deserialize)]
struct FromTemplateRequest {
    template: String,
    name: String,
    members: Option<Vec<String>>,
    project_id: Option<String>,
}

async fn create_from_template(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<FromTemplateRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let template = ROOM_TEMPLATES
        .iter()
        .find(|template| template.key == body.template)
        .map(|template| (template.key, template.name, template.description, template.suggested_members, template.broadcast));
    let Some((key, _, description, suggested, broadcast)) = template else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "unknown template; GET /api/groups/templates lists the available ones",
        );
    };
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "the group name must be 1-128 bytes");
    }
    if state
        .groups()
        .get_group_by_name_for_owner(name, &owner)
        .await
        .map(|found| found.is_some())
        .unwrap_or(false)
    {
        return api_error(StatusCode::CONFLICT, "a group with that name already exists");
    }
    let mut policy = json!({});
    if broadcast {
        policy["mode"] = json!("broadcast");
    }
    let group = GroupRow {
        id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
        name: name.to_string(),
        parent_id: None,
        project_id: body.project_id.clone(),
        description: Some(format!("[{key}] {description}")),
        state: "active".into(),
        policy: policy.to_string(),
        owner_id: Some(owner),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    if let Err(error) = state.groups().insert_group(&group).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let mut added = Vec::new();
    for bot in suggested.iter().map(|name| name.to_string()).chain(body.members.clone().unwrap_or_default()) {
        let bot = bot.trim().to_string();
        if bot.is_empty() || added.contains(&bot) {
            continue;
        }
        if state
            .groups()
            .add_group_member(&group.id, &bot, None)
            .await
            .is_ok()
        {
            added.push(bot);
        }
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "created",
        "operator",
        json!({ "template": key, "members": added }),
    );
    (
        StatusCode::CREATED,
        Json(json!({
            "group": group,
            "members": added,
            "mode": if broadcast { "broadcast" } else { "open" },
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct EscalateRequest {
    subject: String,
    from: Option<String>,
}

async fn escalate_room(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<EscalateRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let subject = body.subject.trim();
    if subject.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the escalation needs a subject");
    }
    let from = body.from.unwrap_or_else(|| "operator".into());
    let message = GroupMessageRow {
        id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
        group_id: group.id.clone(),
        from_bot: from.clone(),
        to_bot: None,
        kind: "escalation".into(),
        content: format!("ÃƒÂ¢Ã¢â‚¬ÂºÃ¢â‚¬Â ESCALATION: {subject}"),
        payload: json!({ "subject": subject, "escalated_at": chrono::Utc::now().to_rfc3339() })
            .to_string(),
        correlation_id: None,
        reply_to: None,
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.groups().insert_group_message(&message).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let _ = state
        .groups()
        .append_group_event(&GroupEventRow {
            id: format!("gevt_{}", uuid::Uuid::now_v7().simple()),
            group_id: group.id.clone(),
            seq: 0,
            kind: "message.escalated".into(),
            actor: Some(from.clone()),
            message: Some(subject.to_string()),
            payload: "{}".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;
    crate::collaboration::live::publish_group_event(
        &group,
        "escalation",
        &from,
        json!({ "id": message.id, "subject": subject }),
    );
    (StatusCode::CREATED, Json(json!({ "message": message_json(&message) }))).into_response()
}

async fn pin_message_link(
    State(state): State<AppState>,
    Path((name, message_id)): Path<(String, String)>,
    principal: Principal,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let message = match state
        .groups()
        .get_group_message_for_owner(&message_id, &owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == group.id => message,
        Ok(_) => return api_error(StatusCode::NOT_FOUND, "message not found in this group"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let key = format!("plugin.messages.pinlinks.v1:{}", group.id);
    let mut links: Vec<Value> = state
        .store
        .kv_get(&key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let link = json!({
        "id": format!("plnk_{}", uuid::Uuid::now_v7().simple()),
        "message_id": message.id,
        "title": message.content.chars().take(120).collect::<String>(),
        "sender": message.from_bot,
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    links.insert(0, link.clone());
    if links.len() > 100 {
        links.truncate(100);
    }
    let serialized = match serde_json::to_string(&links) {
        Ok(serialized) => serialized,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    if let Err(error) = state.store.kv_set(&key, &serialized).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    crate::collaboration::live::publish_group_event(
        &group,
        "link",
        "operator",
        json!({ "link_id": link["id"], "message_id": message.id }),
    );
    (StatusCode::CREATED, Json(json!({ "link": link }))).into_response()
}

#[cfg(test)]
mod reply_admission_tests {
    use super::{
        admission_message_id, bot_reply_admission_key, system_ack_admission_key,
        REPLY_ADMISSION_KEY_PREFIX,
    };
    use std::collections::HashSet;

    /// Pinned cross-crate: `phoenix_messages::BotReplyAdmission` asserts the
    /// same ledger key and reply id for the same `(group, message, bot)`
    /// triple, so the two delivery paths cannot drift apart silently.
    #[test]
    fn reply_ids_match_the_shared_cross_crate_convention() {
        let key = bot_reply_admission_key("grp_a", "gmsg_1", "architect");
        assert_eq!(key, "plugin.bot_reply.admission.v1:grp_a:gmsg_1:architect");
        assert_eq!(
            admission_message_id(&key),
            "reply_b2b2d7313e0853d3a64f632a25f44dc5"
        );
    }

    /// D-19: an acknowledgement is not a reply. After the ACK writes its own
    /// ledger entry, the deterministic reply admission for the same
    /// `(group, message, bot)` must still be free - otherwise the real bot
    /// reply is rejected as a duplicate even though it never ran.
    #[test]
    fn a_system_ack_does_not_consume_the_bot_reply_admission() {
        let reply_key = bot_reply_admission_key("grp_a", "gmsg_1", "architect");
        let ack_key = system_ack_admission_key("grp_a", "gmsg_1", "architect");
        assert_ne!(ack_key, reply_key);
        assert!(
            !ack_key.starts_with(REPLY_ADMISSION_KEY_PREFIX),
            "the acknowledgement must live outside the reply admission namespace: {ack_key}"
        );

        // Simulate the ACK ledger write: only the acknowledgement key is set.
        let mut ledger = HashSet::new();
        assert!(ledger.insert(ack_key.clone()));
        assert!(
            !ledger.contains(&reply_key),
            "the real reply admission must still be free after an acknowledgement"
        );
        assert!(
            !ledger.insert(ack_key.clone()),
            "the acknowledgement itself is still admitted at most once"
        );

        // The rows are distinct too, so the acknowledgement can neither
        // overwrite the real reply nor be overwritten by it in storage.
        assert_ne!(
            admission_message_id(&ack_key),
            admission_message_id(&reply_key)
        );
    }
}

#[cfg(test)]
mod room_list_envelope_tests {
    use super::group_list_envelope;
    use serde_json::json;

    /// The Messages tab reads `rooms`, older clients read `groups`/`data`, and
    /// an empty project is a real answer: every alias carries the list and the
    /// count is present, including zero.
    #[test]
    fn an_empty_room_list_is_an_answer_on_every_alias() {
        let body = group_list_envelope(Vec::new());
        assert_eq!(body["rooms"], json!([]));
        assert_eq!(body["groups"], json!([]));
        assert_eq!(body["data"], json!([]));
        assert_eq!(body["count"], json!(0));
    }

    #[test]
    fn every_alias_carries_the_same_rows_and_count_matches() {
        let rows = vec![
            json!({"name": "project-p1"}),
            json!({"name": "project-p1-specs"}),
        ];
        let body = group_list_envelope(rows);
        assert_eq!(body["rooms"], body["data"]);
        assert_eq!(body["groups"], body["data"]);
        assert_eq!(body["count"], json!(2));
    }
}
