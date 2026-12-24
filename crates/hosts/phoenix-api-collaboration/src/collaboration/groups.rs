use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use phoenix_core::{BotState, PhoenixError, TaskState};
use phoenix_storage_surrealdb::{
    GroupActivityRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow, GroupMessageRow,
    GroupPresenceRow, GroupRow, GroupRuleRow, ProjectCrewRow, ProjectRow, TaskRow,
};

use phoenix_api_kernel::{AppState, Principal};

/// Handles that request sharing with every active member of the room.
///
/// Keep in sync with `phoenix_groupchat::bot_turns::SHARE_ALL_HANDLES` and
/// `phoenix_messages::SHARE_ALL_HANDLES` (a host route crate cannot depend on
/// the plugins). Ordinary messages never fan out.
const SHARE_ALL_HANDLES: &[&str] = &["all", "everyone"];

/// Speaker cap when the room policy is silent. Keep in sync with
/// `phoenix_groupchat::bot_turns::DEFAULT_MAX_CONCURRENT_SPEAKERS`.
const DEFAULT_ROOM_SPEAKER_CAP: usize = 3;

/// Hard ceiling for a policy-supplied speaker cap. Keep in sync with
/// `phoenix_groupchat::bot_turns::MAX_CONCURRENT_SPEAKERS`.
const MAX_ROOM_SPEAKER_CAP: usize = 8;

/// Bounds of the project context stored on one durable bot turn. The plugin
/// renders the bundle under its own hard character budget
/// (`phoenix_groupchat::project_context::PROJECT_CONTEXT_CHAR_BUDGET`).
const CONTEXT_MAX_CREW: usize = 32;
const CONTEXT_MAX_TASKS: usize = 12;
const CONTEXT_MAX_MESSAGES: usize = 8;
const CONTEXT_MAX_DESCRIPTION_CHARS: usize = 2_000;
const CONTEXT_MAX_INSTRUCTIONS_CHARS: usize = 2_000;
const CONTEXT_MAX_TASK_CHARS: usize = 200;
const CONTEXT_MAX_MESSAGE_CHARS: usize = 300;

/// Task states that still count as open board work for the context bundle.
const OPEN_TASK_STATES: &[&str] = &[
    "pending",
    "ready",
    "running",
    "waiting_dependency",
    "retrying",
    "verifying",
    "blocked",
];

/// Message kinds the messages plugin records as compact system notices,
/// never as chat transcript messages.
///
/// Keep in sync with `phoenix_messages::SYSTEM_NOTICE_KINDS`
/// (`crates/plugins/work/phoenix-messages/src/domain/message.rs`): a host
/// route crate cannot depend on the plugin, so both sides pin the list in
/// tests. An ACK (or a pause notice, or a bot-turn failure) is a notice: it
/// stays stored but is never served as a message and never counts as a reply.
const SYSTEM_NOTICE_KINDS: &[&str] = &["system_ack", "system_notice", "bot_turn_failed"];

/// Whether a stored row is a compact system notice rather than a chat message.
fn is_system_notice(message: &GroupMessageRow) -> bool {
    SYSTEM_NOTICE_KINDS.contains(&message.kind.as_str())
}

/// The chat transcript of a page: notices stay stored but are never served as
/// messages.
fn transcript_rows(messages: Vec<GroupMessageRow>) -> Vec<GroupMessageRow> {
    messages
        .into_iter()
        .filter(|message| !is_system_notice(message))
        .collect()
}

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
        .route("/api/groups/{name}/polls/{poll_id}/vote", post(vote_poll))
        .route("/api/groups/{name}/polls/{poll_id}/close", post(close_poll))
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
    /// Client retry key: a resent request addresses the same source message,
    /// so its acknowledgements and bot turns are admitted once.
    #[serde(default, alias = "client_message_id", alias = "message_id")]
    pub idempotency_key: Option<String>,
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
        Some(name) if !name.is_empty() => match state
            .groups()
            .get_group_by_name_for_owner(name, &owner)
            .await
        {
            Ok(Some(group)) => Some(group.id),
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "parent group not found"),
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        _ => None,
    };
    // Fetch this owner's rooms and filter by parent only when the caller asked
    // for one. A bare list is every room, subgroups included: the Messages
    // workspace matches its flat conversation list against this, so dropping
    // children here made whole branches disappear.
    let fetch = limit.saturating_mul(4).clamp(1, 10_000);
    let groups = match state.groups().list_groups_for_owner(&owner, fetch).await {
        Ok(groups) => groups,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let groups: Vec<_> = groups
        .into_iter()
        .filter(|group| match parent.as_deref() {
            Some(id) => group.parent_id.as_deref() == Some(id),
            None => true,
        })
        .take(limit)
        .collect();
    let mut list = Vec::new();
    for group in &groups {
        match group_list_row(&state, group).await {
            Ok(row) => list.push(row),
            Err(response) => return response,
        }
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
            match state
                .groups()
                .get_group_by_name_for_owner(parent, &owner)
                .await
            {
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

async fn get_group(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let member_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    // Read the room whole: once notices share the message table, neither a
    // bounded page nor the storage row count can say how many chat messages
    // the room holds. The repository caps this read at its own maximum.
    let mut rows = match state
        .groups()
        .list_group_messages(&group.id, usize::MAX)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let message_count = rows
        .iter()
        .filter(|message| !is_system_notice(message))
        .count();
    // The published page is the newest 100 rows, split exactly like the
    // messages plugin serves a room: chat messages in `messages`, compact
    // system rows in `notices`.
    let newest = rows.split_off(rows.len().saturating_sub(100));
    let message_views: Vec<Value> = newest
        .iter()
        .filter(|message| !is_system_notice(message))
        .map(message_json)
        .collect();
    let notice_views: Vec<Value> = newest
        .iter()
        .filter(|message| is_system_notice(message))
        .map(notice_json)
        .collect();
    let mut obj = group_json(&group);
    if let Value::Object(ref mut map) = obj {
        map.insert("members".into(), json!(member_names));
        map.insert("status".into(), json!(group.state));
        map.insert("messages".into(), json!(message_views.clone()));
        map.insert("recent_messages".into(), json!(message_views));
        map.insert("notices".into(), json!(notice_views));
        map.insert("message_count".into(), json!(message_count));
    }
    Json(obj).into_response()
}

async fn delete_group(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn group_tree(State(state): State<AppState>, principal: Principal) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    match state.groups().list_groups_for_owner(&owner, 1000).await {
        Ok(groups) => {
            let nodes = tree_nodes(&groups);
            Json(json!({
                "ok": true,
                "nodes": nodes.clone(),
                "data": nodes,
                "count": groups.len(),
            }))
            .into_response()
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
                match group_list_row(&state, group).await {
                    Ok(row) => list.push(row),
                    Err(response) => return response,
                }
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
async fn group_list_row(state: &AppState, group: &GroupRow) -> Result<Value, Response> {
    let mut obj = group_json(group);
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.to_string(),
            ))
        }
    };
    let member_names = members
        .iter()
        .map(|m| m.bot_name.clone())
        .collect::<Vec<_>>();
    if let Value::Object(ref mut map) = obj {
        map.insert("members".into(), json!(member_names));
        map.insert("status".into(), json!(group.state));
    }
    Ok(obj)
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

async fn get_profile(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn get_roster(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let presence = match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => presence,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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

async fn list_members(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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
        Ok(rows) => {
            let messages = transcript_rows(rows);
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

async fn list_threads(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let messages = match state.groups().list_group_messages(&group.id, 1_000).await {
        Ok(messages) => messages,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let threads = thread_summaries(&messages);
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
    if room_is_broadcast(&group.policy)
        && !room_is_broadcast_allowed(&state, &group.id, &from_bot).await
    {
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
        id: match body
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
        {
            // A retry key addresses one source message: the derived id makes a
            // resent request upsert the same row, so its acknowledgements and
            // bot turns hit the same admission triples instead of running twice.
            Some(key) => source_message_id(&group.name, &from_bot, key),
            None => format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
        },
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

    // One member read serves the share-all plan, the routing fallback and the
    // turn dispatch. A failed read must not silently look like an empty room.
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => {
            tracing::warn!(%error, group = %group.id, "could not list group members for mention routing");
            Vec::new()
        }
    };
    // An explicit share-all request (`@all` / `@everyone`) is the only way a
    // message reaches the whole room. It is planned once and reused for the
    // acknowledgements and the durable turns so both agree on the targets.
    let share_all = share_all_requested(content);
    let share_all_targets = if share_all && room_dispatches_turns(&group.policy) {
        let candidates = share_all_candidates(&state, &group, &members).await;
        plan_share_all_targets(&candidates, room_speaker_cap(&group.policy))
    } else {
        Vec::new()
    };
    let mut next_speakers = if share_all {
        share_all_targets.clone()
    } else {
        mentioned_handles(content)
    };
    if next_speakers.is_empty() && !share_all {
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
    // The three-speaker acknowledgement cap is the historical mention
    // behavior. A share-all request is already capped by the room policy.
    if !share_all && next_speakers.len() > 3 {
        next_speakers.truncate(3);
    }

    let silence_requested = ["[SILENT]", "NO_REPLY"]
        .iter()
        .any(|token| content.to_uppercase().contains(token));
    if !silence_requested && (message.from_bot == "operator" || message.from_bot == "user") {
        if !room_is_active(&group) {
            // A non-active room takes no bot work: no acknowledgements and no
            // durable turns, just one honest notice (deterministic id, so a
            // replay upserts the same row instead of stacking notices).
            post_room_pause_notice(&state, &group, &message).await;
        } else {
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
            // An explicit mention or share-all request is real work: queue one
            // durable turn per targeted bot. Messages without either keep the
            // acknowledgement-only behavior and never spend tokens.
            enqueue_group_bot_turns(
                &state,
                &group,
                &message,
                &members,
                &owner,
                share_all,
                &share_all_targets,
            )
            .await;
        }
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
        .and_then(|policy| {
            policy
                .get("mode")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .as_deref()
        == Some("broadcast")
}

async fn room_is_broadcast_allowed(state: &AppState, group_id: &str, who: &str) -> bool {
    if matches!(who, "operator" | "user" | "human" | "system") {
        return true;
    }
    match state.groups().list_group_members(group_id).await {
        Ok(members) => members.iter().any(|member| {
            member.bot_name == who
                && member
                    .role
                    .as_deref()
                    .map(|role| matches!(role, "lead" | "admin" | "operator" | "owner"))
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

/// Deterministic source message id for one `(room, sender, retry key)`.
///
/// Mirrors `phoenix_messages::source_message_id` so a resent request addresses
/// the same row - and therefore the same acknowledgement and bot reply
/// admission triples - whichever route serves the retry. The id is derived,
/// never taken from the client, so a caller cannot overwrite another row.
fn source_message_id(room: &str, sender: &str, key: &str) -> String {
    let seed = format!(
        "messages:source:{}:{}:{}",
        room.trim(),
        sender.trim(),
        key.trim()
    );
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, seed.as_bytes());
    format!("msg-{}", id.simple())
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

/// One candidate for a share-all fan-out with the lifecycle fields that gate it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShareCandidate {
    name: String,
    state: String,
    paused_reason: Option<String>,
    archived_at: Option<String>,
}

/// Handles mentioned in a message, in order and deduplicated
/// case-insensitively. Mirrors `phoenix_groupchat::mentioned_handles`.
fn mentioned_handles(content: &str) -> Vec<String> {
    let mut handles: Vec<String> = Vec::new();
    for word in content.split_whitespace() {
        let Some(candidate) = word.strip_prefix('@') else {
            continue;
        };
        let clean = candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
        if clean.is_empty()
            || handles
                .iter()
                .any(|handle| handle.eq_ignore_ascii_case(clean))
        {
            continue;
        }
        handles.push(clean.to_string());
    }
    handles
}

/// Whether the message explicitly asks to share with every active member.
///
/// `@all` / `@everyone` is the request form. Ordinary messages - including
/// "hello all" without the `@` - never fan out.
fn share_all_requested(content: &str) -> bool {
    mentioned_handles(content).iter().any(|handle| {
        SHARE_ALL_HANDLES
            .iter()
            .any(|token| handle.eq_ignore_ascii_case(token))
    })
}

/// Speaker cap for one source message, clamped to `1..=8`.
fn room_speaker_cap(policy: &str) -> usize {
    let value: Value = serde_json::from_str(policy).unwrap_or(Value::Null);
    value
        .pointer("/phoenix_group_chat/max_concurrent_speakers")
        .or_else(|| value.get("max_concurrent_speakers"))
        .and_then(Value::as_u64)
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or(DEFAULT_ROOM_SPEAKER_CAP)
        .clamp(1, MAX_ROOM_SPEAKER_CAP)
}

/// Whether the room mode dispatches automatic turns at all.
///
/// Mirrors `phoenix_groupchat::room_turn_mode`: the plugin policy first, then
/// the room API's top-level broadcast announcement, then mention. Share-all is
/// only honored in mention mode; the managed runner suppresses the rest.
fn room_dispatches_turns(policy: &str) -> bool {
    if room_is_broadcast(policy) {
        return false;
    }
    let value: Value = serde_json::from_str(policy).unwrap_or(Value::Null);
    match value
        .pointer("/phoenix_group_chat/mode")
        .and_then(Value::as_str)
    {
        None => true,
        Some(mode) => mode.eq_ignore_ascii_case("mention"),
    }
}

/// Whether a room may dispatch any bot work.
///
/// Only the literal `active` state is active. Paused, archived and any state
/// this build does not know are conservatively refused: an unknown state is
/// never read as active. Keep in sync with the same check in
/// `phoenix-cli/src/server/serve.rs` (the runner).
fn room_is_active(group: &GroupRow) -> bool {
    group.archived_at.is_none() && room_state_is_active(&group.state)
}

fn room_state_is_active(state: &str) -> bool {
    state.trim().eq_ignore_ascii_case("active")
}

/// Human label for a non-active room; an unknown state is reported raw.
fn room_state_label(state: &str) -> String {
    let raw = state.trim();
    match raw.to_ascii_lowercase().as_str() {
        "paused" => "paused".into(),
        "archived" => "archived".into(),
        "" => "not active (no state recorded)".into(),
        _ => format!("not active (state: {raw})"),
    }
}

/// One honest pause notice for a source message.
///
/// The id is derived from the source message, so every refused dispatch of
/// that message upserts the same row: one notice, never a stack.
fn room_pause_notice(group: &GroupRow, source: &GroupMessageRow) -> GroupMessageRow {
    let state = if group.archived_at.is_some() {
        "archived"
    } else {
        group.state.as_str()
    };
    GroupMessageRow {
        id: format!("notice-paused-{}", source.id),
        group_id: group.id.clone(),
        from_bot: "system".into(),
        to_bot: Some(source.from_bot.clone()),
        kind: "system_notice".into(),
        content: format!(
            "No bot work will run in #{}: the room is {}.",
            group.name,
            room_state_label(state)
        ),
        payload: json!({ "system": true, "room_state": state }).to_string(),
        correlation_id: source.correlation_id.clone(),
        reply_to: Some(source.id.clone()),
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

async fn post_room_pause_notice(state: &AppState, group: &GroupRow, source: &GroupMessageRow) {
    let notice = room_pause_notice(group, source);
    if let Err(error) = state.groups().insert_group_message(&notice).await {
        tracing::warn!(%error, group = %group.id, "could not post the room pause notice");
    }
}

/// Whether a bot may execute a turn, from its stored lifecycle fields.
///
/// Keep in sync with `phoenix_groupchat::bot_turn_eligibility`: archived and
/// paused bots never run, and only dispatchable states (active, sleeping) do.
fn bot_can_take_turn(candidate: &ShareCandidate) -> bool {
    if candidate.archived_at.is_some() || candidate.paused_reason.is_some() {
        return false;
    }
    BotState::parse(&candidate.state).is_some_and(|state| state.is_dispatchable())
}

/// Deterministic share-all target list: eligible bots only, sorted by name,
/// deduplicated and capped.
fn plan_share_all_targets(candidates: &[ShareCandidate], cap: usize) -> Vec<String> {
    let cap = cap.clamp(1, MAX_ROOM_SPEAKER_CAP);
    let mut eligible: Vec<String> = candidates
        .iter()
        .filter(|candidate| bot_can_take_turn(candidate))
        .map(|candidate| candidate.name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    eligible.sort();
    eligible.dedup();
    eligible.truncate(cap);
    eligible
}

/// Active crew of the room's project, read through the project repository.
///
/// Empty when the room has no project, no project repository, or no crew rows;
/// callers then fall back to the room's active members.
async fn project_crew_names(state: &AppState, group: &GroupRow) -> Vec<String> {
    let Some(project_id) = group
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Vec::new();
    };
    let Some(repository) = state.project_repository.as_ref() else {
        return Vec::new();
    };
    let repository = match group.owner_id.as_deref() {
        Some(owner) if !owner.trim().is_empty() => repository.scoped_to(owner),
        _ => repository.clone(),
    };
    match repository.list_domain_rows("crew", project_id).await {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|row| serde_json::from_value::<ProjectCrewRow>(row).ok())
            .filter(|row| row.state == "active")
            .map(|row| row.agent)
            .collect(),
        Err(error) => {
            tracing::warn!(%error, project = project_id, "could not read the project crew");
            Vec::new()
        }
    }
}

/// Lifecycle snapshots for every bot a share-all message could reach.
///
/// The roster is the project crew when the room is project-linked, otherwise
/// the room's active members. A bot missing from the bot repository is never
/// dispatched: an unknown identity cannot be checked for pause state.
async fn share_all_candidates(
    state: &AppState,
    group: &GroupRow,
    members: &[GroupMemberRow],
) -> Vec<ShareCandidate> {
    let mut names = project_crew_names(state, group).await;
    if names.is_empty() {
        names = members
            .iter()
            .filter(|member| member.state == "active")
            .map(|member| member.bot_name.clone())
            .collect();
    }
    let mut candidates = Vec::new();
    for name in names {
        match state.bots().get_bot_by_name(&name).await {
            Ok(Some(bot)) => candidates.push(ShareCandidate {
                name: bot.name,
                state: bot.state,
                paused_reason: bot.paused_reason,
                archived_at: bot.archived_at,
            }),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, bot = %name, "could not read a bot profile for share-all planning");
            }
        }
    }
    candidates
}

/// Queue one durable bot turn per targeted bot.
///
/// The record id is deterministic (`{message id}:{bot}`), so a duplicate
/// mention, a share-all replay or a replayed request cannot queue a second
/// turn. The reply itself is admitted exactly once under the real reply
/// namespace by the managed runner; this function never spends tokens.
async fn enqueue_group_bot_turns(
    state: &AppState,
    group: &GroupRow,
    message: &GroupMessageRow,
    members: &[GroupMemberRow],
    owner: &str,
    share_all: bool,
    share_all_targets: &[String],
) {
    let Some(ledger) = state.capability_ledger.as_ref() else {
        return;
    };
    let ledger = ledger.scoped_to(owner);
    let targets = if share_all {
        share_all_targets.to_vec()
    } else {
        let active = members
            .iter()
            .filter(|member| member.state == "active")
            .map(|member| member.bot_name.as_str())
            .collect::<Vec<_>>();
        let mut targets: Vec<String> = Vec::new();
        for handle in mentioned_handles(&message.content) {
            let Some(member) = active
                .iter()
                .find(|member| member.eq_ignore_ascii_case(&handle))
            else {
                continue;
            };
            if targets
                .iter()
                .any(|target| target.eq_ignore_ascii_case(member))
            {
                continue;
            }
            // The bot identity is the normalized lowercase name used by the
            // bot repository; the room member row may keep another casing.
            targets.push(member.to_ascii_lowercase());
        }
        targets
    };
    if targets.is_empty() {
        return;
    }
    // The project context is read once per source message and copied to every
    // turn of that message, so all turns of one fan-out see the same bundle.
    let project_context = project_context_for_room(state, group, owner, &message.id).await;
    for (rank, bot) in targets.into_iter().enumerate() {
        let admission_key = bot_reply_admission_key(&group.id, &message.id, &bot);
        let record_id = format!("{}:{}", message.id, bot);
        // Schema consumed by `phoenix_groupchat::bot_turns::BotTurn::from_body`;
        // keep the two crates in sync (the plugin cannot be a dependency of
        // this host route crate).
        let mut body = json!({
            "kind": "bot_turn",
            "run_id": record_id,
            "objective": format!("@{bot} answers @{} in #{}", message.from_bot, group.name),
            "group_id": group.id.clone(),
            "group": group.name.clone(),
            "message_id": message.id.clone(),
            "bot": bot.clone(),
            "admission_key": admission_key,
            "rank": rank,
            "share_all": share_all,
            "created_at": chrono::Utc::now().to_rfc3339(),
        });
        if let Some(context) = &project_context {
            body["project_context"] = context.clone();
        }
        match ledger
            .put("group_run", &record_id, "queued", body, Some(0))
            .await
        {
            Ok(_) => tracing::info!(
                group = %group.id,
                message = %message.id,
                bot = %bot,
                rank,
                share_all,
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

/// Clip to a character (not byte) budget.
fn clip_chars(value: &str, max_chars: usize) -> String {
    value.trim().chars().take(max_chars).collect()
}

/// Human-readable instructions from a stored project constitution.
///
/// The constitution is the project's instruction document; an object carries
/// `instructions` or `rules`, anything else is rendered compactly.
fn project_instructions(constitution: &str) -> Option<String> {
    let raw = constitution.trim();
    if raw.is_empty() || raw == "{}" || raw == "null" {
        return None;
    }
    let text = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(value)) => value,
        Ok(Value::Object(map)) => {
            let selected = map
                .get("instructions")
                .or_else(|| map.get("rules"))
                .map(|value| match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                });
            selected.unwrap_or_else(|| Value::Object(map).to_string())
        }
        Ok(Value::Null) => return None,
        Ok(other) => other.to_string(),
        Err(_) => raw.to_string(),
    };
    let clipped = clip_chars(&text, CONTEXT_MAX_INSTRUCTIONS_CHARS);
    (!clipped.is_empty()).then_some(clipped)
}

fn task_summary(task: &TaskRow) -> String {
    let mut line = format!("[{}] {}", task.state, task.title.trim());
    if let Some(owner) = task
        .owner_agent
        .as_deref()
        .map(str::trim)
        .filter(|owner| !owner.is_empty())
    {
        line.push_str(&format!(" (owner: {owner})"));
    }
    clip_chars(&line, CONTEXT_MAX_TASK_CHARS)
}

/// One summary line per open board task of the project, read through the task
/// repository (the same rows the board shows - no second task store).
async fn open_task_summaries(state: &AppState, project_id: &str, owner: &str) -> Vec<String> {
    let Some(repository) = state.tasks() else {
        return Vec::new();
    };
    let repository = repository.scoped_to(owner);
    let mut by_id: std::collections::BTreeMap<String, TaskRow> = std::collections::BTreeMap::new();
    for raw in OPEN_TASK_STATES {
        let Some(task_state) = TaskState::parse(raw) else {
            continue;
        };
        match repository.list_tasks_by_state(task_state, 200).await {
            Ok(rows) => {
                for task in rows {
                    if task.project_id.as_deref() == Some(project_id) {
                        by_id.entry(task.id.clone()).or_insert(task);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, state = raw, "could not list open board tasks for the project context");
            }
        }
    }
    let mut tasks: Vec<TaskRow> = by_id.into_values().collect();
    tasks.sort_by(|left, right| {
        right
            .priority
            .cmp(&left.priority)
            .then_with(|| left.created_at.cmp(&right.created_at))
            .then_with(|| left.id.cmp(&right.id))
    });
    tasks
        .iter()
        .take(CONTEXT_MAX_TASKS)
        .map(task_summary)
        .collect()
}

/// The bounded project context stored on one turn, or `None` when the
/// projection is not project-scoped.
fn project_context_value(
    project: &ProjectRow,
    crew: &[String],
    tasks: &[String],
    messages: &[GroupMessageRow],
) -> Option<Value> {
    if project.id.trim().is_empty() || project.name.trim().is_empty() {
        return None;
    }
    let description = project
        .description
        .as_deref()
        .map(|value| clip_chars(value, CONTEXT_MAX_DESCRIPTION_CHARS))
        .filter(|value| !value.is_empty());
    let recent_messages: Vec<String> = messages
        .iter()
        .rev()
        .take(CONTEXT_MAX_MESSAGES)
        .rev()
        .map(|message| {
            let content = message.content.replace('\n', " ");
            clip_chars(
                &format!("{}: {content}", message.from_bot),
                CONTEXT_MAX_MESSAGE_CHARS,
            )
        })
        .collect();
    Some(json!({
        "project_id": project.id,
        "name": project.name,
        "description": description,
        "instructions": project_instructions(&project.constitution),
        "crew": crew.iter().take(CONTEXT_MAX_CREW).cloned().collect::<Vec<_>>(),
        "open_tasks": tasks.iter().take(CONTEXT_MAX_TASKS).cloned().collect::<Vec<_>>(),
        "recent_messages": recent_messages,
    }))
}

/// Assemble the project context of one room turn from the existing
/// repositories: the project row (name, description, constitution), its active
/// crew, the open board tasks and the last room messages.
///
/// `None` when the room does not belong to a project. Every read is best
/// effort: a failed secondary read is logged and the bundle is still produced
/// from what was available, while a missing project means no bundle at all.
async fn project_context_for_room(
    state: &AppState,
    group: &GroupRow,
    owner: &str,
    source_message_id: &str,
) -> Option<Value> {
    let project_id = group
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())?;
    let repository = state.project_repository.as_ref()?;
    let project = match repository.scoped_to(owner).get_project(project_id).await {
        Ok(Some(project)) => project,
        Ok(None) => return None,
        Err(error) => {
            tracing::warn!(%error, project = project_id, "could not read the project for the bot turn context");
            return None;
        }
    };
    let crew = project_crew_names(state, group).await;
    let tasks = open_task_summaries(state, project_id, owner).await;
    let messages = match state.groups().list_group_messages(&group.id, 40).await {
        Ok(rows) => transcript_rows(rows),
        Err(error) => {
            tracing::warn!(%error, group = %group.id, "could not read the room messages for the bot turn context");
            return project_context_value(&project, &crew, &tasks, &[]);
        }
    };
    // The triggering message already frames the turn; it is not repeated in
    // the recent-message list.
    let recent: Vec<GroupMessageRow> = messages
        .into_iter()
        .filter(|message| message.id != source_message_id)
        .collect();
    project_context_value(&project, &crew, &tasks, &recent)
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
    let messages = match state.groups().list_group_messages(&group.id, 1000).await {
        Ok(messages) => transcript_rows(messages),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    let forwarded_data = json!({
        "id": forwarded.id,
        "content": forwarded.content,
        "kind": forwarded.kind,
        "reply_to": forwarded.reply_to,
    });
    crate::collaboration::live::publish_group_event(
        &group,
        "message",
        &forwarded.from_bot,
        forwarded_data,
    );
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
            match state.groups().insert_group_message(&copy).await {
                Ok(()) => {
                    let copy_data = json!({
                        "id": copy.id,
                        "content": copy.content,
                        "kind": copy.kind,
                        "reply_to": copy.reply_to,
                    });
                    crate::collaboration::live::publish_group_event(
                        &target_group,
                        "message",
                        &copy.from_bot,
                        copy_data,
                    );
                }
                Err(error) => {
                    tracing::warn!(%error, group = %target_group.id, "could not copy the forwarded message");
                }
            }
        }
    }
    (StatusCode::CREATED, Json(message_json(&forwarded))).into_response()
}

async fn pinned_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let messages = match state.groups().list_group_messages(&group.id, 1000).await {
        Ok(messages) => transcript_rows(messages),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let data = messages
        .iter()
        .filter(|message| message.pinned)
        .map(message_json)
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn unread_count(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let group = match resolve(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let count = match state
        .groups()
        .count_group_unread(&group.id, "operator")
        .await
    {
        Ok(count) => count,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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

async fn get_typing(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn list_presence(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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
    let bot_filter = query
        .bot
        .as_deref()
        .map(str::trim)
        .filter(|bot| !bot.is_empty());
    let activity = match state
        .groups()
        .list_group_activity(&group.id, bot_filter, limit)
        .await
    {
        Ok(activity) => activity,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let presence = match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => presence,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let claims = match state.groups().list_group_claims(&group.id).await {
        Ok(claims) => claims,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };

    let member_names = members
        .iter()
        .map(|member| member.bot_name.clone())
        .collect::<Vec<_>>();
    let active_members = members
        .iter()
        .filter(|member| member.state == "active")
        .map(|member| member.bot_name.clone())
        .collect::<HashSet<_>>();
    let live_claims = claims
        .iter()
        .filter(|claim| claim.state != "released")
        .collect::<Vec<_>>();

    // The same union `/coordination` reports: active members plus anyone
    // holding a live claim. Nothing here is assumed to be present.
    let mut bots = active_members.iter().cloned().collect::<Vec<_>>();
    for claim in &live_claims {
        if !bots.contains(&claim.bot_name) {
            bots.push(claim.bot_name.clone());
        }
    }
    bots.sort();
    bots.dedup();
    let effective_members = bots.clone();
    if let Some(bot) = bot_filter {
        bots.retain(|candidate| candidate == bot);
    }

    let now = now_seconds();
    let presence_by_bot = presence
        .iter()
        .map(|row| (row.bot_name.as_str(), row))
        .collect::<HashMap<_, _>>();
    let mut agents = bots
        .iter()
        .map(|bot| {
            let held = live_claims
                .iter()
                .copied()
                .filter(|claim| claim.bot_name == *bot)
                .collect::<Vec<_>>();
            measured_agent_json(
                bot,
                &group.name,
                presence_by_bot.get(bot.as_str()).copied(),
                &held,
                now,
            )
        })
        .collect::<Vec<_>>();
    // Urgent rows survive the page cap: a crashed bot must never be dropped
    // just because its name sorts late.
    agents.sort_by(|a, b| {
        let rank = |agent: &Value| {
            urgency_rank(
                agent
                    .get("activity")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
            )
        };
        let name = |agent: &Value| {
            agent
                .get("bot_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        rank(a).cmp(&rank(b)).then_with(|| name(a).cmp(&name(b)))
    });
    agents.truncate(limit);

    let mut by_activity = BTreeMap::<String, usize>::new();
    let mut by_tone = BTreeMap::<String, usize>::new();
    let mut activity_by_bot = BTreeMap::<String, String>::new();
    for agent in &agents {
        let activity = agent
            .get("activity")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        let tone = agent
            .get("tone")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        *by_activity.entry(activity.clone()).or_default() += 1;
        *by_tone.entry(tone).or_default() += 1;
        if let Some(bot) = agent.get("bot_name").and_then(Value::as_str) {
            activity_by_bot.insert(bot.to_owned(), activity);
        }
    }

    let visible_claims = live_claims
        .iter()
        .copied()
        .filter(|claim| bot_filter.is_none_or(|bot| claim.bot_name == bot))
        .collect::<Vec<_>>();
    let claims_json = claims
        .iter()
        .filter(|claim| bot_filter.is_none_or(|bot| claim.bot_name == bot))
        .map(|claim| activity_claim_json(claim))
        .collect::<Vec<_>>();
    let orphaned = visible_claims
        .iter()
        .filter(|claim| !active_members.contains(&claim.bot_name))
        .map(|claim| activity_claim_json(claim))
        .collect::<Vec<_>>();
    let conflicts = claim_conflicts(&visible_claims, &activity_by_bot);

    let count = agents.len();
    Json(json!({
        "room": group.name,
        "agents": agents,
        "count": count,
        "by_activity": by_activity,
        "by_tone": by_tone,
        "claims": claims_json,
        "live_claim_count": visible_claims.len(),
        "conflicts": conflicts,
        "orphaned": orphaned,
        "members": member_names,
        "direct_count": active_members.len(),
        "effective_members": effective_members.clone(),
        "effective_count": effective_members.len(),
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

/// Map a recorded presence word to the activity vocabulary the messages UI
/// renders. Mirrors `group_coordination::activity_from_presence`; the two must
/// speak the same words until the mapping has one owner.
fn activity_from_presence(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "working" | "busy" | "running" => "working",
        "idle" | "online" | "ready" | "available" => "idle",
        "blocked" | "waiting" | "waiting_approval" | "paused" => "blocked",
        "unresponsive" | "stale" | "stalled" => "unresponsive",
        "crashed" | "dead" => "crashed",
        "offline" | "sleeping" | "away" => "offline",
        _ => "unknown",
    }
}

fn tone_of_activity(activity: &str) -> &'static str {
    match activity {
        "working" => "busy",
        "idle" => "ok",
        "blocked" | "unresponsive" => "warn",
        "crashed" => "bad",
        "offline" => "off",
        _ => "unknown",
    }
}

/// Health is a separate axis from activity: only words Phoenix records as a
/// health verdict are reported, everything else stays null.
fn health_from_presence(status: &str) -> Option<&'static str> {
    match status.trim().to_ascii_lowercase().as_str() {
        "healthy" => Some("healthy"),
        "stale" => Some("stale"),
        "stalled" => Some("stalled"),
        "sleeping" => Some("sleeping"),
        "dead" => Some("dead"),
        _ => None,
    }
}

/// Most-urgent-first rank, matching the frontend's `urgencyRank`, so a page cap
/// never hides a crashed bot behind idle ones.
fn urgency_rank(activity: &str) -> u8 {
    match activity {
        "crashed" => 0,
        "unresponsive" => 1,
        "blocked" => 2,
        "working" => 3,
        "unknown" => 4,
        "idle" => 5,
        "offline" => 6,
        _ => 7,
    }
}

fn rfc3339_seconds(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.timestamp_millis() as f64 / 1000.0)
}

fn now_seconds() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

/// One bot's activity, derived only from what the room recorded: a presence
/// row and live resource claims. Nothing measured reads `unknown` - never
/// `idle` or `healthy`, which are verdicts the room never gave.
fn measured_agent_json(
    bot: &str,
    room: &str,
    presence: Option<&GroupPresenceRow>,
    held: &[&phoenix_storage_surrealdb::GroupClaimRow],
    now: f64,
) -> Value {
    let recorded = presence.map(|row| row.status.clone());
    let mapped = recorded
        .as_deref()
        .map(activity_from_presence)
        .unwrap_or("unknown");
    let (activity, source, reason) = match mapped {
        "crashed" => ("crashed", "health", "presence_crashed"),
        "unresponsive" => ("unresponsive", "heartbeat", "presence_unresponsive"),
        "blocked" => ("blocked", "heartbeat", "presence_blocked"),
        "offline" => ("offline", "heartbeat", "presence_offline"),
        "working" => ("working", "heartbeat", "presence_working"),
        _ if !held.is_empty() => ("working", "claim", "holds_live_claim"),
        "idle" => ("idle", "heartbeat", "presence_idle"),
        _ if recorded.is_some() => ("unknown", "heartbeat", "unmapped_presence_status"),
        _ => ("unknown", "absent", "no_activity_evidence"),
    };
    let heartbeat_at = presence.and_then(|row| rfc3339_seconds(&row.last_seen_at));
    let since = held
        .iter()
        .filter_map(|claim| rfc3339_seconds(&claim.claimed_at))
        .fold(heartbeat_at, |current, value| match current {
            Some(existing) => Some(existing.max(value)),
            None => Some(value),
        });
    let claim_ids = held
        .iter()
        .map(|claim| claim.id.clone())
        .collect::<Vec<_>>();
    let held_paths = held
        .iter()
        .map(|claim| claim.resource.clone())
        .collect::<Vec<_>>();
    let attributed_by = match source {
        "claim" => "claim",
        "heartbeat" | "health" => "heartbeat",
        _ => "unattributed",
    };
    let detail = match reason {
        "holds_live_claim" => format!("holding {} live claim(s) in {room}", held.len()),
        "presence_crashed" => "presence records this bot as crashed".to_owned(),
        "presence_blocked" => "presence records this bot as blocked".to_owned(),
        "presence_unresponsive" => "presence records this bot as unresponsive".to_owned(),
        "presence_offline" => "presence records this bot as offline".to_owned(),
        "presence_idle" => "presence records this bot as idle".to_owned(),
        "presence_working" => "presence records this bot as working".to_owned(),
        "unmapped_presence_status" => format!(
            "presence recorded the unrecognised status `{}`",
            recorded.as_deref().unwrap_or_default()
        ),
        _ => "no presence row and no claim in this room".to_owned(),
    };
    let health = recorded.as_deref().and_then(health_from_presence);
    json!({
        "bot_name": bot,
        "activity": activity,
        "detail": detail,
        "tone": tone_of_activity(activity),
        "since": since,
        "run_id": Value::Null,
        "claim_ids": claim_ids,
        "held_paths": held_paths,
        "health": health,
        "recorded_status": recorded,
        "last_heartbeat_at": heartbeat_at,
        "seconds_since_heartbeat": heartbeat_at.map(|at| (now - at).max(0.0)),
        "attributed_by": attributed_by,
        "room_name": room,
        "evidence": {
            "source": source,
            "reason": reason,
            "detail": detail,
            "run": Value::Null,
            "last_heartbeat_at": heartbeat_at,
            "seconds_since_heartbeat": heartbeat_at.map(|at| (now - at).max(0.0)),
        },
    })
}

/// One group claim in the shape the activity panel reads (`WorkClaim`).
/// Fields the group claim store does not record stay null instead of being
/// filled with a plausible default.
fn activity_claim_json(claim: &phoenix_storage_surrealdb::GroupClaimRow) -> Value {
    json!({
        "claim_id": claim.id,
        "id": claim.id,
        "holder": claim.bot_name,
        "bot_name": claim.bot_name,
        "subject": claim.resource,
        "resource": claim.resource,
        "kind": Value::Null,
        "intent": Value::Null,
        "state": claim.state,
        "live": claim.state != "released",
        "detail": claim.detail,
        "created_at": claim.claimed_at,
        "claimed_at": claim.claimed_at,
        "released_at": claim.released_at,
        "orphaned_at": Value::Null,
    })
}

/// True when one resource is the other or a path prefix of it. The group claim
/// store keeps one row per resource, so exact duplicates cannot exist, but a
/// directory claim and a file claim under it can.
fn resources_overlap(first: &str, second: &str) -> bool {
    let first = first.trim_end_matches('/');
    let second = second.trim_end_matches('/');
    first == second
        || first
            .strip_prefix(second)
            .is_some_and(|rest| rest.starts_with('/'))
        || second
            .strip_prefix(first)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn claim_conflicts(
    live: &[&phoenix_storage_surrealdb::GroupClaimRow],
    activity_by_bot: &BTreeMap<String, String>,
) -> Vec<Value> {
    let mut conflicts = Vec::new();
    for (index, first) in live.iter().enumerate() {
        for second in live.iter().skip(index + 1) {
            if first.bot_name == second.bot_name
                || !resources_overlap(&first.resource, &second.resource)
            {
                continue;
            }
            let mut holders = vec![first.bot_name.clone(), second.bot_name.clone()];
            holders.sort();
            holders.dedup();
            let states = holders
                .iter()
                .map(|holder| {
                    (
                        holder.clone(),
                        activity_by_bot
                            .get(holder)
                            .cloned()
                            .unwrap_or_else(|| "unknown".to_owned()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let dead = holders
                .iter()
                .find(|holder| states.get(holder.as_str()).map(String::as_str) == Some("crashed"));
            conflicts.push(json!({
                "subject": format!("{} + {}", first.resource, second.resource),
                "kind": "resource",
                "holders": holders,
                "claim_ids": [first.id, second.id],
                "reasons": [first.detail, second.detail],
                "states": states,
                "reclaimable": dead.is_some(),
                "dead_holder": dead,
                "detail": format!(
                    "{} and {} overlap on {} and {}",
                    holders[0], holders[1], first.resource, second.resource
                ),
            }));
        }
    }
    conflicts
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

async fn reconcile(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn attendance(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn roll_call(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn list_claims(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn list_rules(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn preview_rules(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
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

async fn list_links(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn list_goals(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn children(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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
            Json(json!({"data": children.iter().map(group_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn descendants(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn ancestors(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn get_policy(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn get_project_link(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn clear_project_link(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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

async fn list_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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
        .map(transcript_rows)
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

/// The flat `/tree` payload: every owned room exactly once, ordered by path.
fn tree_nodes(groups: &[GroupRow]) -> Vec<Value> {
    let mut nodes = groups
        .iter()
        .map(|group| node_json(group, groups, &mut Vec::new()))
        .collect::<Vec<_>>();
    nodes.sort_by(|a, b| {
        let path = |node: &Value| {
            node.pointer("/scope/path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        path(a).cmp(&path(b))
    });
    nodes
}

/// One `/tree` node.
///
/// Shape (a stable contract for the Messages workspace and the War Room
/// picker):
/// - top level: the stored room fields (`id`/`room_id`, `name`, `state`, ...),
/// - `scope`: the nesting facts a client must not recompute - `room_id`,
///   `parents` (visibility edges; today the stored `parent_id`),
///   `authority_parent`, `path`, `depth`, `state`, `children` (direct child
///   ids),
/// - `children`: the same node shape for every direct child, recursively,
/// - `child_ids` / `child_count`: the direct children by id and their number.
///
/// The endpoint carries every room in its flat `nodes` list, so a client can
/// rebuild the forest from `scope.parents` alone; nested `children` is for
/// clients that walk the tree. Only measured facts are emitted: relay policy
/// fields are absent rather than defaulted, and a client applies its own
/// defaults.
fn node_json(group: &GroupRow, groups: &[GroupRow], ancestors: &mut Vec<String>) -> Value {
    let (path, depth) = room_path(group, groups);
    let children = groups
        .iter()
        .filter(|child| child.parent_id.as_deref() == Some(group.id.as_str()))
        .collect::<Vec<_>>();
    let child_ids = children
        .iter()
        .map(|child| child.id.clone())
        .collect::<Vec<_>>();
    ancestors.push(group.id.clone());
    let mut child_nodes = Vec::new();
    for child in &children {
        if ancestors.contains(&child.id) {
            continue;
        }
        child_nodes.push(node_json(child, groups, ancestors));
    }
    ancestors.pop();
    let parents = group.parent_id.iter().cloned().collect::<Vec<_>>();
    let mut node = group_json(group);
    if let Value::Object(ref mut map) = node {
        map.insert(
            "scope".into(),
            json!({
                "room_id": group.id,
                "parents": parents,
                "authority_parent": group.parent_id,
                "path": path,
                "depth": depth,
                "state": group.state,
                "children": child_ids,
            }),
        );
        map.insert("children".into(), json!(child_nodes));
        map.insert("child_ids".into(), json!(child_ids));
        map.insert("child_count".into(), json!(child_ids.len()));
    }
    node
}

/// The room's path from its root and its depth.
///
/// Derived within the listed forest: a parent that is not in the list is not
/// invented, the room reads as a root. A parent cycle stops instead of
/// recursing forever.
fn room_path(group: &GroupRow, groups: &[GroupRow]) -> (String, usize) {
    let mut names = vec![group.name.clone()];
    let mut seen = HashSet::new();
    seen.insert(group.id.as_str());
    let mut current = group.parent_id.as_deref();
    let mut depth = 0usize;
    while let Some(parent_id) = current {
        if !seen.insert(parent_id) {
            break;
        }
        let Some(parent) = groups.iter().find(|candidate| candidate.id == parent_id) else {
            break;
        };
        names.push(parent.name.clone());
        current = parent.parent_id.as_deref();
        depth += 1;
    }
    names.reverse();
    (names.join("/"), depth)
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

/// A compact system notice (ACK, pause notice, bot-turn failure), shaped like
/// `phoenix_messages::SystemNotice` without ever entering the transcript.
fn notice_json(message: &GroupMessageRow) -> Value {
    json!({
        "id": message.id,
        "kind": message.kind,
        "content": message.content,
        "reply_to": message.reply_to,
        "to": message.to_bot,
        "at": message.created_at,
    })
}

/// Thread roots of the chat transcript with their reply counts.
///
/// Notices are excluded from both sides: an ACK that points at a root is not
/// a reply, so it must neither create a thread nor inflate one.
fn thread_summaries(messages: &[GroupMessageRow]) -> Vec<Value> {
    let messages: Vec<&GroupMessageRow> = messages
        .iter()
        .filter(|message| !is_system_notice(message))
        .collect();
    let mut replies = HashMap::<String, usize>::new();
    for message in &messages {
        if let Some(root_id) = message.reply_to.as_deref() {
            *replies.entry(root_id.to_owned()).or_default() += 1;
        }
    }
    messages
        .iter()
        .filter_map(|message| {
            let reply_count = replies.get(&message.id).copied().unwrap_or_default();
            (message.reply_to.is_none() && reply_count > 0).then(|| {
                let mut value = message_json(message);
                value["reply_count"] = json!(reply_count);
                value
            })
        })
        .collect()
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
    match state
        .store
        .kv_get(&format!("{POLLS_KEY_PREFIX}{group_id}"))
        .await
    {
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

async fn list_polls(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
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
        return api_error(
            StatusCode::BAD_REQUEST,
            "mode must be 'broadcast' or 'open'",
        );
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
        // Plain UTF-8: this literal used to be mojibake (UTF-8 read back as
        // Windows-1252), which the UI rendered as "coder Ã¢... reviewer".
        description: "coder → reviewer → QA handoffs for one project. Card moves mirror here.",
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
        .map(|template| {
            (
                template.key,
                template.name,
                template.description,
                template.suggested_members,
                template.broadcast,
            )
        });
    let Some((key, _, description, suggested, broadcast)) = template else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "unknown template; GET /api/groups/templates lists the available ones",
        );
    };
    let name = body.name.trim();
    if name.is_empty() || name.len() > 128 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the group name must be 1-128 bytes",
        );
    }
    if state
        .groups()
        .get_group_by_name_for_owner(name, &owner)
        .await
        .map(|found| found.is_some())
        .unwrap_or(false)
    {
        return api_error(
            StatusCode::CONFLICT,
            "a group with that name already exists",
        );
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
    for bot in suggested
        .iter()
        .map(|name| name.to_string())
        .chain(body.members.clone().unwrap_or_default())
    {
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

/// Prefix of a stored escalation message, as plain UTF-8.
///
/// The old literal was double-encoded mojibake. Rows already stored keep
/// their mojibake: this constant only fixes messages written from now on and
/// nothing rewrites history.
const ESCALATION_PREFIX: &str = "⛔ ESCALATION";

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
        content: format!("{ESCALATION_PREFIX}: {subject}"),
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
    (
        StatusCode::CREATED,
        Json(json!({ "message": message_json(&message) })),
    )
        .into_response()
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

#[cfg(test)]
mod measured_activity_tests {
    use super::{measured_agent_json, tree_nodes, ESCALATION_PREFIX, ROOM_TEMPLATES};
    use phoenix_storage_surrealdb::{GroupClaimRow, GroupPresenceRow, GroupRow};
    use serde_json::{json, Value};

    fn room(id: &str, name: &str, parent: Option<&str>) -> GroupRow {
        GroupRow {
            id: id.into(),
            name: name.into(),
            parent_id: parent.map(str::to_owned),
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some("owner-a".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    fn presence(bot: &str, status: &str) -> GroupPresenceRow {
        GroupPresenceRow {
            group_id: "room".into(),
            bot_name: bot.into(),
            status: status.into(),
            note: None,
            last_seen_at: "2026-01-01T00:00:05Z".into(),
        }
    }

    fn claim(id: &str, bot: &str, resource: &str) -> GroupClaimRow {
        GroupClaimRow {
            id: id.into(),
            group_id: "room".into(),
            bot_name: bot.into(),
            resource: resource.into(),
            detail: None,
            state: "held".into(),
            claimed_at: "2026-01-01T00:00:03Z".into(),
            released_at: None,
        }
    }

    /// A silent member is `unknown`, never `idle` or `healthy`: the room
    /// measured nothing, so the row may not claim a verdict.
    #[test]
    fn a_bot_with_no_evidence_is_unknown_not_idle_or_healthy() {
        let agent = measured_agent_json("coder", "room", None, &[], 0.0);
        assert_eq!(agent["activity"], "unknown");
        assert_eq!(agent["tone"], "unknown");
        assert_eq!(agent["health"], Value::Null);
        assert_eq!(agent["attributed_by"], "unattributed");
        assert_eq!(agent["evidence"]["reason"], "no_activity_evidence");
    }

    #[test]
    fn presence_and_claims_are_the_only_sources_of_activity() {
        let recorded = presence("coder", "working");
        let agent = measured_agent_json("coder", "room", Some(&recorded), &[], 0.0);
        assert_eq!(agent["activity"], "working");
        assert_eq!(agent["tone"], "busy");
        assert_eq!(agent["last_heartbeat_at"], json!(1_767_225_605.0));

        let held = claim("gclm_1", "coder", "src/lib.rs");
        let agent = measured_agent_json("coder", "room", None, &[&held], 0.0);
        assert_eq!(agent["activity"], "working");
        assert_eq!(agent["attributed_by"], "claim");
        assert_eq!(agent["held_paths"], json!(["src/lib.rs"]));

        let recorded = presence("coder", "idle");
        let agent = measured_agent_json("coder", "room", Some(&recorded), &[], 0.0);
        assert_eq!(agent["activity"], "idle");
        assert_eq!(agent["health"], Value::Null, "idle is not a health verdict");
    }

    /// Every room is in the flat list once, and each node carries the scope
    /// the client builds the forest from plus its nested children.
    #[test]
    fn a_tree_node_carries_scope_and_nested_children() {
        let groups = vec![
            room("root", "community", None),
            room("child", "backend", Some("root")),
            room("grandchild", "api", Some("child")),
        ];
        let nodes = tree_nodes(&groups);
        assert_eq!(nodes.len(), 3, "every room is in the flat list");
        let api = nodes
            .iter()
            .find(|node| node["room_id"] == "grandchild")
            .expect("grandchild node");
        assert_eq!(api["scope"]["parents"], json!(["child"]));
        assert_eq!(api["scope"]["authority_parent"], "child");
        assert_eq!(api["scope"]["path"], "community/backend/api");
        assert_eq!(api["scope"]["depth"], 2);
        assert_eq!(api["scope"]["state"], "active");

        let root = nodes
            .iter()
            .find(|node| node["room_id"] == "root")
            .expect("root node");
        assert_eq!(root["child_count"], 1);
        assert_eq!(root["children"][0]["room_id"], "child");
        assert_eq!(root["children"][0]["children"][0]["room_id"], "grandchild");
    }

    #[test]
    fn a_parent_cycle_is_bounded() {
        let groups = vec![room("a", "a", Some("b")), room("b", "b", Some("a"))];
        let nodes = tree_nodes(&groups);
        assert_eq!(nodes.len(), 2);
    }

    /// The two literals that used to be mojibake. Only new writes are fixed;
    /// stored rows are not repaired.
    #[test]
    fn the_template_and_escalation_text_is_plain_utf8() {
        let pipeline = ROOM_TEMPLATES
            .iter()
            .find(|template| template.key == "pipeline")
            .expect("pipeline template");
        assert_eq!(
            pipeline.description,
            "coder → reviewer → QA handoffs for one project. Card moves mirror here."
        );
        assert_eq!(ESCALATION_PREFIX, "⛔ ESCALATION");
        assert!(!format!("{ESCALATION_PREFIX}: subject").contains('Ã'));
    }
}

#[cfg(test)]
mod share_all_and_project_context_tests {
    use super::{
        bot_can_take_turn, plan_share_all_targets, project_context_value, room_dispatches_turns,
        room_speaker_cap, share_all_requested, ShareCandidate, CONTEXT_MAX_CREW,
        CONTEXT_MAX_DESCRIPTION_CHARS, CONTEXT_MAX_MESSAGES, CONTEXT_MAX_TASK_CHARS,
    };
    use phoenix_storage_surrealdb::{GroupMessageRow, ProjectRow};

    fn candidate(
        name: &str,
        state: &str,
        paused: Option<&str>,
        archived: Option<&str>,
    ) -> ShareCandidate {
        ShareCandidate {
            name: name.into(),
            state: state.into(),
            paused_reason: paused.map(str::to_owned),
            archived_at: archived.map(str::to_owned),
        }
    }

    fn message(id: &str, sender: &str, content: &str) -> GroupMessageRow {
        GroupMessageRow {
            id: id.into(),
            group_id: "grp_room".into(),
            from_bot: sender.into(),
            to_bot: None,
            kind: "note".into(),
            content: content.into(),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: None,
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn project() -> ProjectRow {
        ProjectRow {
            id: "prj_1".into(),
            name: "Phoenix".into(),
            description: Some("Local-first agent OS".into()),
            constitution: r#"{"instructions":"keep it clean"}"#.into(),
            phase: "build".into(),
            state: "active".into(),
            owner_id: Some("owner-1".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
            company_id: None,
            folder: None,
            presentation: None,
        }
    }

    /// Share-all planning: paused, archived and non-dispatchable bots are
    /// excluded, duplicates fold and the policy cap is respected.
    #[test]
    fn share_all_plans_only_dispatchable_bots_within_the_cap() {
        let candidates = vec![
            candidate("alice", "active", None, None),
            candidate("bob", "active", Some("operator pause"), None),
            candidate("carol", "suspended", None, None),
            candidate("dave", "sleeping", None, None),
            candidate("erin", "active", None, Some("2026-01-01")),
            candidate("Alice", "active", None, None),
        ];
        assert_eq!(
            plan_share_all_targets(&candidates, 8),
            vec!["alice", "dave"]
        );
        assert_eq!(plan_share_all_targets(&candidates, 1), vec!["alice"]);
        assert_eq!(
            plan_share_all_targets(&candidates, 0),
            vec!["alice"],
            "the cap clamps to at least one speaker"
        );
    }

    #[test]
    fn an_unknown_bot_state_is_not_dispatchable() {
        assert!(!bot_can_take_turn(&candidate(
            "mystery",
            "hyperdrive",
            None,
            None
        )));
    }

    #[test]
    fn share_all_is_explicit_and_never_an_ordinary_word() {
        assert!(!share_all_requested("hello all"));
        assert!(!share_all_requested("@allison hi"));
        assert!(share_all_requested("@ALL hi"));
        assert!(share_all_requested("@everyone hi"));
    }

    #[test]
    fn the_room_speaker_cap_is_clamped() {
        assert_eq!(room_speaker_cap("{}"), 3);
        assert_eq!(room_speaker_cap(r#"{"max_concurrent_speakers":999}"#), 8);
        assert_eq!(room_speaker_cap(r#"{"max_concurrent_speakers":0}"#), 1);
        assert_eq!(
            room_speaker_cap(r#"{"phoenix_group_chat":{"max_concurrent_speakers":2}}"#),
            2
        );
    }

    #[test]
    fn share_all_respects_the_room_mode() {
        assert!(room_dispatches_turns("{}"));
        assert!(room_dispatches_turns(
            r#"{"phoenix_group_chat":{"mode":"mention"}}"#
        ));
        assert!(!room_dispatches_turns(
            r#"{"phoenix_group_chat":{"mode":"parallel"}}"#
        ));
        assert!(!room_dispatches_turns(r#"{"mode":"broadcast"}"#));
    }

    /// The bundle is project-scoped (no project id, no bundle) and every
    /// section is bounded.
    #[test]
    fn the_project_context_is_project_scoped_and_bounded() {
        let project = project();
        let crew: Vec<String> = (0..100).map(|index| format!("crew-{index}")).collect();
        let tasks = vec!["[ready] Fix login".to_string()];
        let messages: Vec<GroupMessageRow> = (0..100)
            .map(|index| {
                message(
                    &format!("gmsg_{index}"),
                    "operator",
                    &format!("line {index}"),
                )
            })
            .collect();
        let context =
            project_context_value(&project, &crew, &tasks, &messages).expect("project context");
        assert_eq!(context["project_id"], "prj_1");
        assert_eq!(context["name"], "Phoenix");
        assert_eq!(context["instructions"], "keep it clean");
        assert_eq!(
            context["crew"].as_array().map(Vec::len),
            Some(CONTEXT_MAX_CREW)
        );
        assert_eq!(
            context["recent_messages"].as_array().map(Vec::len),
            Some(CONTEXT_MAX_MESSAGES)
        );
        assert_eq!(
            context["recent_messages"][0], "operator: line 92",
            "only the last messages are kept, oldest first"
        );
        assert!(
            context["open_tasks"][0]
                .as_str()
                .unwrap_or("")
                .chars()
                .count()
                <= CONTEXT_MAX_TASK_CHARS
        );

        let mut unscoped = project.clone();
        unscoped.id = String::new();
        assert!(
            project_context_value(&unscoped, &crew, &tasks, &messages).is_none(),
            "a projection without a project id must not produce a bundle"
        );
    }

    #[test]
    fn a_huge_project_description_is_clipped() {
        let mut project = project();
        project.description = Some("d".repeat(CONTEXT_MAX_DESCRIPTION_CHARS * 4));
        let context = project_context_value(&project, &[], &[], &[]).expect("project context");
        assert_eq!(
            context["description"].as_str().map(str::len),
            Some(CONTEXT_MAX_DESCRIPTION_CHARS)
        );
    }
}

#[cfg(test)]
mod notice_partition_and_room_state_tests {
    use super::{
        room_pause_notice, room_state_is_active, room_state_label, source_message_id,
        thread_summaries, transcript_rows, SYSTEM_NOTICE_KINDS,
    };
    use phoenix_storage_surrealdb::{GroupMessageRow, GroupRow};

    fn message(id: &str, kind: &str, reply_to: Option<&str>) -> GroupMessageRow {
        GroupMessageRow {
            id: id.into(),
            group_id: "grp_room".into(),
            from_bot: "operator".into(),
            to_bot: None,
            kind: kind.into(),
            content: format!("row {id}"),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: reply_to.map(str::to_owned),
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn room(state: &str) -> GroupRow {
        GroupRow {
            id: "grp_room".into(),
            name: "war-room".into(),
            parent_id: None,
            project_id: None,
            description: None,
            state: state.into(),
            policy: "{}".into(),
            owner_id: Some("owner-1".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    /// The kind list is pinned across crates: the messages plugin classifies
    /// exactly these rows as notices, so the host must not drift.
    #[test]
    fn the_system_notice_kinds_are_pinned_across_crates() {
        assert_eq!(
            SYSTEM_NOTICE_KINDS,
            &["system_ack", "system_notice", "bot_turn_failed"]
        );
    }

    /// V-21: an ACK (and every other system row) is a notice, never a
    /// transcript message; ordinary rows keep their order.
    #[test]
    fn an_ack_is_a_notice_and_never_a_transcript_message() {
        let rows = vec![
            message("m1", "note", None),
            message("ack", "system_ack", Some("m1")),
            message("paused", "system_notice", Some("m1")),
            message("failed", "bot_turn_failed", Some("m1")),
            message("m2", "bot_reply", Some("m1")),
            message("evt", "system_event", None),
        ];
        let ids: Vec<String> = transcript_rows(rows)
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids, vec!["m1", "m2", "evt"]);
    }

    /// V-21: a notice that points at a thread root is not a reply and must not
    /// inflate the thread's reply count.
    #[test]
    fn a_notice_reply_does_not_inflate_a_thread_count() {
        let rows = vec![
            message("root", "note", None),
            message("ack", "system_ack", Some("root")),
            message("answer", "bot_reply", Some("root")),
        ];
        let threads = thread_summaries(&rows);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0]["id"], "root");
        assert_eq!(threads[0]["reply_count"], 1);
    }

    /// V-23: only the literal active state dispatches; an unknown state is
    /// conservatively refused and reported raw instead of read as active.
    #[test]
    fn only_the_literal_active_state_is_active() {
        assert!(room_state_is_active("active"));
        assert!(room_state_is_active(" Active "));
        for state in ["paused", "archived", "hyperdrive", ""] {
            assert!(!room_state_is_active(state), "{state}");
        }
        assert_eq!(room_state_label("paused"), "paused");
        assert_eq!(room_state_label("archived"), "archived");
        assert_eq!(
            room_state_label("hyperdrive"),
            "not active (state: hyperdrive)"
        );
    }

    /// V-23: one honest notice per source message; a replay upserts the same
    /// row instead of stacking notices.
    #[test]
    fn a_pause_notice_is_one_honest_row_per_source_message() {
        let paused_room = room("paused");
        let source = message("gmsg_1", "note", None);
        let first = room_pause_notice(&paused_room, &source);
        let replay = room_pause_notice(&paused_room, &source);
        assert_eq!(first.id, "notice-paused-gmsg_1");
        assert_eq!(first.id, replay.id);
        assert_eq!(first.kind, "system_notice");
        assert_eq!(first.reply_to.as_deref(), Some("gmsg_1"));
        assert!(
            first.content.contains("paused"),
            "the notice must state the pause: {}",
            first.content
        );

        let unknown = room_pause_notice(&room("hyperdrive"), &source);
        assert!(
            unknown.content.contains("hyperdrive"),
            "an unknown state must be reported raw: {}",
            unknown.content
        );
        assert!(
            !unknown.content.to_lowercase().contains("is active"),
            "an unknown state must never be announced as active: {}",
            unknown.content
        );
    }

    /// V-22: a retry key addresses one source message, so the ACK and reply
    /// admissions of the retry collapse onto the same triple.
    #[test]
    fn a_retry_key_addresses_one_source_message() {
        let first = source_message_id("war-room", "operator", "retry-1");
        assert_eq!(
            first,
            source_message_id(" war-room ", " operator ", " retry-1 ")
        );
        assert_ne!(first, source_message_id("war-room", "operator", "retry-2"));
        assert_ne!(first, source_message_id("war-room", "alice", "retry-1"));
        assert_ne!(
            first,
            source_message_id("other-room", "operator", "retry-1")
        );
        assert!(first.starts_with("msg-"));
    }
}
