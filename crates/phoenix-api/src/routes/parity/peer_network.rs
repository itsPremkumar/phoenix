//! Peer network: identity, pairing, invitations, conversations, transcripts.
//!
//! Alpha exposes a full peer-to-peer surface. Phoenix had only
//! `/api/peers` (identity, invites, pairings, receipts). This module adds the rest
//! without inventing a second peer store:
//!
//! * **identity, invitations and pairings** go through the existing durable
//!   [`PeerRepository`]. No SQLite fallback: if the repository is absent the route
//!   answers 503, per the storage rule.
//! * **trust, auto-reply policy, conversations and messages** live in the capability
//!   ledger. They are presentation and policy state around a pairing, not a second
//!   copy of it.
//! * **transcripts** are projections over conversation messages (plus the journal),
//!   so there is exactly one record of what was said.
//!
//! Security posture:
//!
//! * inbound remote messages require an existing pairing for the claimed peer; an
//!   unknown peer is refused (403) instead of silently stored.
//! * every route is owner-scoped through `Principal`; a peer id is not a capability.
//! * the well-known agent card is registered like any other route, so it inherits the
//!   API's authentication middleware. Serving it anonymously would need a public
//!   mount, which is deliberately not introduced here.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::CapabilityLedger;
use phoenix_storage::PeerRepository;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, new_id, not_found,
    ok, record_json, required_str, unavailable,
};
use crate::AppState;

const TRUST: &str = "peer_trust";
const AUTO_REPLY: &str = "peer_auto_reply";
const CONVERSATION: &str = "peer_conversation";
const MESSAGE: &str = "peer_message";
const DISCOVERY: &str = "peer_discovery_run";
const PUBLISH: &str = "peer_github_publish";
const REMOTE_PAIR: &str = "peer_remote_pairing";

/// The peer-network routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/peer-network/status", get(status))
        .route("/api/peer-network/peers", get(list_peers))
        .route("/api/peer-network/discover", post(discover))
        .route("/api/peer-network/github/publish", post(github_publish))
        .route("/api/peer-network/pair", post(pair))
        .route("/api/peer-network/pair/rotate", post(rotate_pair))
        .route("/api/peer-network/invite", get(invite))
        .route("/api/peer-network/invite/redeem", post(redeem_invite))
        .route("/api/peer-network/peers/{peer_id}", get(peer_detail))
        .route("/api/peer-network/peers/{peer_id}/trust", patch(set_trust))
        .route(
            "/api/peer-network/peers/{peer_id}/auto-reply",
            patch(set_auto_reply),
        )
        .route(
            "/api/peer-network/conversations",
            get(list_conversations).post(create_conversation),
        )
        .route(
            "/api/peer-network/conversations/{conversation_id}",
            get(get_conversation),
        )
        .route(
            "/api/peer-network/conversations/{conversation_id}/messages",
            get(list_messages).post(post_message),
        )
        .route("/api/peer-network/messages", post(send_message))
        .route("/api/peer-network/messages/{message_id}/read", post(mark_read))
        .route("/api/peer-network/transcripts", get(list_transcripts))
        .route("/api/peer-network/transcripts/search", get(search_transcripts))
        .route(
            "/api/peer-network/transcripts/analytics",
            get(transcript_analytics),
        )
        .route(
            "/api/peer-network/transcripts/{conversation_id}",
            get(get_transcript),
        )
        .route(
            "/api/peer-network/transcripts/{conversation_id}/turns/{run_id}",
            get(transcript_turn),
        )
        .route(
            "/api/peer-network/transcripts/{conversation_id}/turns/{run_id}/trace",
            get(transcript_trace),
        )
        .route(
            "/api/peer-network/transcripts/{conversation_id}/export",
            get(export_transcript),
        )
        .route("/api/peer-network/card", get(agent_card))
        .route("/.well-known/agent.json", get(agent_card_alias))
        .route("/.well-known/agent-card.json", get(agent_card_alias))
        .route("/api/peer-network/remote/pair", post(remote_pair))
        .route("/api/peer-network/inbound/messages", post(inbound_message))
}

/// The durable peer repository, or the 503 the caller must report.
fn repository(state: &AppState) -> Result<std::sync::Arc<dyn PeerRepository>, Response> {
    state
        .peer_repository
        .clone()
        .ok_or_else(|| unavailable("the peer repository is not configured for this installation"))
}

fn ledger(
    state: &AppState,
    principal: &Principal,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    ledger_for(state, principal)
}

async fn status(State(state): State<AppState>, principal: Principal) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let pairings = match repository.list_peer_pairings().await {
        Ok(pairings) => pairings,
        Err(error) => return map_error(error),
    };
    let conversations = match ledger.list(CONVERSATION, None, 500).await {
        Ok(rows) => rows.len(),
        Err(error) => return map_error(error),
    };
    let messages = match ledger.list(MESSAGE, None, 500).await {
        Ok(rows) => rows.len(),
        Err(error) => return map_error(error),
    };
    ok(json!({
        "transport": "phoenix-peer",
        "paired_peers": pairings.len(),
        "pairings": pairings,
        "conversations": conversations,
        "messages": messages,
    }))
}

async fn list_peers(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let identities = match repository.list_peer_identities(limit).await {
        Ok(identities) => identities,
        Err(error) => return map_error(error),
    };
    let pairings = match repository.list_peer_pairings().await {
        Ok(pairings) => pairings,
        Err(error) => return map_error(error),
    };
    ok(json!({
        "peers": identities,
        "pairings": pairings,
        "count": identities.len(),
    }))
}

async fn discover(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = new_id("discovery");
    let record = json!({
        "state": "requested",
        "found": 0,
        "state_only": true,
        "detail": "mDNS/LAN discovery is not wired; the request is recorded and no peers were probed",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(DISCOVERY, &id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, DISCOVERY, &id, "discovery_requested", json!({})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({"request_id": id, "state": "requested", "state_only": true, "found": 0, "record": record_json(&record)})),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn github_publish(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = new_id("publish");
    let record = json!({
        "target": body.get("target").cloned().unwrap_or(Value::Null),
        "state": "requested",
        "state_only": true,
        "detail": "publishing the agent card to a GitHub repository is not wired",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(PUBLISH, &id, "requested", record, Some(0)).await {
        Ok(record) => (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({"publish_id": id, "state": "requested", "state_only": true, "record": record_json(&record)})),
        )
            .into_response(),
        Err(error) => map_error(error),
    }
}

async fn pair(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("chat").to_owned();
    if !matches!(scope.as_str(), "chat" | "tools" | "full") {
        return bad("`scope` must be chat, tools or full");
    }
    let hide = body.get("hide_from_ui").and_then(Value::as_bool).unwrap_or(false);
    match repository.pair_with_peer(&peer_id, &scope, hide).await {
        Ok(pairing) => created(json!({"pairing": pairing})),
        Err(error) => map_error(error),
    }
}

async fn rotate_pair(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("chat").to_owned();
    let existing = match repository.peer_pairing(&peer_id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    if existing.is_none() {
        return not_found(format!("pairing for peer `{peer_id}`"));
    }
    if let Err(error) = repository.revoke_peer_pairing(&peer_id).await {
        return map_error(error);
    }
    match repository.pair_with_peer(&peer_id, &scope, false).await {
        Ok(pairing) => ok(json!({"rotated": true, "pairing": pairing})),
        Err(error) => map_error(error),
    }
}

async fn invite(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.create_peer_invite("peer", None, 3_600).await {
        Ok(invite) => created(json!({"invite": invite})),
        Err(error) => map_error(error),
    }
}

async fn redeem_invite(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let _ = principal;
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let code = match required_str(&body, "code") {
        Ok(code) => code,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    let peer_name = body
        .get("peer_name")
        .and_then(Value::as_str)
        .unwrap_or("peer")
        .to_owned();
    match repository.accept_peer_invite(&code, &peer_id, &peer_name).await {
        Ok((invite, pairing)) => ok(json!({"invite": invite, "pairing": pairing})),
        Err(error) => map_error(error),
    }
}

async fn peer_detail(
    State(state): State<AppState>,
    principal: Principal,
    Path(peer_id): Path<String>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let pairing = match repository.peer_pairing(&peer_id).await {
        Ok(pairing) => pairing,
        Err(error) => return map_error(error),
    };
    let trust = match ledger.get(TRUST, &peer_id).await {
        Ok(trust) => trust.map(|record| record.body),
        Err(error) => return map_error(error),
    };
    let auto_reply = match ledger.get(AUTO_REPLY, &peer_id).await {
        Ok(policy) => policy.map(|record| record.body),
        Err(error) => return map_error(error),
    };
    if pairing.is_none() && trust.is_none() && auto_reply.is_none() {
        return not_found(format!("peer `{peer_id}`"));
    }
    ok(json!({
        "peer_id": peer_id,
        "pairing": pairing,
        "trust": trust.unwrap_or(Value::Null),
        "auto_reply": auto_reply.unwrap_or(Value::Null),
    }))
}

async fn set_trust(
    State(state): State<AppState>,
    principal: Principal,
    Path(peer_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let level = match required_str(&body, "trust") {
        Ok(level) => level,
        Err(response) => return response,
    };
    if !matches!(level.as_str(), "untrusted" | "known" | "trusted" | "blocked") {
        return bad("`trust` must be untrusted, known, trusted or blocked");
    }
    let record = json!({
        "peer_id": peer_id,
        "trust": level,
        "note": body.get("note").cloned().unwrap_or(Value::Null),
        "updated_at": crate::routes::iso_now(),
    });
    let existing = match ledger.get(TRUST, &peer_id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger.put(TRUST, &peer_id, &level, record, version).await {
        Ok(record) => {
            let _ = journal(&ledger, TRUST, &peer_id, "trust_changed", json!({"trust": level})).await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn set_auto_reply(
    State(state): State<AppState>,
    principal: Principal,
    Path(peer_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let enabled = match body.get("enabled").and_then(Value::as_bool) {
        Some(enabled) => enabled,
        None => return bad("`enabled` is required"),
    };
    let record = json!({
        "peer_id": peer_id,
        "enabled": enabled,
        "max_replies": body.get("max_replies").cloned().unwrap_or(Value::Null),
        "updated_at": crate::routes::iso_now(),
    });
    let existing = match ledger.get(AUTO_REPLY, &peer_id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    let state_name = if enabled { "enabled" } else { "disabled" };
    match ledger.put(AUTO_REPLY, &peer_id, state_name, record, version).await {
        Ok(record) => {
            let _ = journal(&ledger, AUTO_REPLY, &peer_id, "auto_reply_changed",
                json!({"enabled": enabled})).await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}
async fn create_conversation(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    let id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("conv"));
    let record = json!({
        "conversation_id": id,
        "peer_id": peer_id,
        "topic": body.get("topic").cloned().unwrap_or(Value::Null),
        "participants": body.get("participants").cloned().unwrap_or_else(|| json!([])),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(CONVERSATION, &id, "open", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &id, "conversation_opened",
                json!({"peer_id": peer_id})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_conversations(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    match ledger.list(CONVERSATION, params.get("state").map(String::as_str), limit).await {
        Ok(rows) => {
            let conversations: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"conversations": conversations, "count": conversations.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn get_conversation(
    State(state): State<AppState>,
    principal: Principal,
    Path(conversation_id): Path<String>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, CONVERSATION, &conversation_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let messages = messages_for(&ledger, &conversation_id).await;
    match messages {
        Ok(messages) => {
            let mut value = record_json(&record);
            value["message_count"] = json!(messages.len());
            value["last_message"] = messages.last().cloned().unwrap_or(Value::Null);
            ok(value)
        }
        Err(response) => response,
    }
}

/// All messages of one conversation, oldest first.
async fn messages_for(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    conversation_id: &str,
) -> Result<Vec<Value>, Response> {
    let rows = ledger.list(MESSAGE, None, 500).await.map_err(map_error)?;
    let mut messages: Vec<Value> = rows
        .into_iter()
        .filter(|record| {
            record.body.get("conversation_id").and_then(Value::as_str) == Some(conversation_id)
        })
        .map(|record| {
            let mut value = record_json(&record);
            value["read"] = json!(record.state == "read");
            value
        })
        .collect();
    messages.reverse();
    Ok(messages)
}

async fn list_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(conversation_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CONVERSATION, &conversation_id).await {
        return response;
    }
    match messages_for(&ledger, &conversation_id).await {
        Ok(mut messages) => {
            if let Some(after) = params.get("after") {
                messages.retain(|message| {
                    message.get("created_at").and_then(Value::as_str).map(str::to_owned).unwrap_or_default()
                        > *after
                });
            }
            let limit = limit_from(params.get("limit").map(String::as_str));
            let total = messages.len();
            messages.truncate(limit);
            ok(json!({
                "conversation_id": conversation_id,
                "messages": messages,
                "count": messages.len(),
                "total": total,
            }))
        }
        Err(response) => response,
    }
}

fn message_record(conversation_id: &str, peer_id: &str, body: &Value) -> Result<(String, Value), Response> {
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| body.get("body").and_then(Value::as_str))
        .or_else(|| body.get("content").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    if text.trim().is_empty() {
        return Err(bad("`text` is required and must not be empty"));
    }
    let id = body
        .get("message_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("msg"));
    let record = json!({
        "message_id": id,
        "conversation_id": conversation_id,
        "peer_id": peer_id,
        "direction": body.get("direction").and_then(Value::as_str).unwrap_or("outbound"),
        "role": body.get("role").and_then(Value::as_str).unwrap_or("operator"),
        "text": text,
        "run_id": body.get("run_id").cloned().unwrap_or(Value::Null),
        "created_at": crate::routes::iso_now(),
    });
    Ok((id, record))
}

async fn post_message(
    State(state): State<AppState>,
    principal: Principal,
    Path(conversation_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let conversation = match load(&ledger, CONVERSATION, &conversation_id).await {
        Ok(conversation) => conversation,
        Err(response) => return response,
    };
    let peer_id = conversation
        .body
        .get("peer_id")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let (id, record) = match message_record(&conversation_id, &peer_id, &body) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.put(MESSAGE, &id, "unread", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_appended",
                json!({"message_id": id})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn send_message(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let conversation_id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let peer_id = body
        .get("peer_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (conversation_id, peer_id) = match (conversation_id, peer_id) {
        (Some(conversation_id), peer) => {
            let conversation = match load(&ledger, CONVERSATION, &conversation_id).await {
                Ok(conversation) => conversation,
                Err(response) => return response,
            };
            let peer_id = peer.unwrap_or_else(|| {
                conversation
                    .body
                    .get("peer_id")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_owned()
            });
            (conversation_id, peer_id)
        }
        (None, Some(peer_id)) => {
            let id = new_id("conv");
            let record = json!({
                "conversation_id": id,
                "peer_id": peer_id,
                "participants": [],
                "created_at": crate::routes::iso_now(),
                "auto_created": true,
            });
            if let Err(error) = ledger.put(CONVERSATION, &id, "open", record, Some(0)).await {
                return map_error(error);
            }
            (id, peer_id)
        }
        (None, None) => {
            return bad("either `conversation_id` or `peer_id` is required");
        }
    };
    let (id, record) = match message_record(&conversation_id, &peer_id, &body) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.put(MESSAGE, &id, "unread", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_appended",
                json!({"message_id": id})).await;
            created(json!({"message": record_json(&record), "conversation_id": conversation_id}))
        }
        Err(error) => map_error(error),
    }
}

async fn mark_read(
    State(state): State<AppState>,
    principal: Principal,
    Path(message_id): Path<String>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let message = match load(&ledger, MESSAGE, &message_id).await {
        Ok(message) => message,
        Err(response) => return response,
    };
    if message.state == "read" {
        return ok(json!({"message_id": message_id, "read": true, "changed": false}));
    }
    // One write, guarded by the version that was read: marking a message read must not
    // race a concurrent append into an inconsistent state.
    let mut body = message.body.clone();
    body["read_at"] = json!(crate::routes::iso_now());
    match ledger
        .put(MESSAGE, &message_id, "read", body, Some(message.version))
        .await
    {
        Ok(record) => {
            let _ = journal(&ledger, MESSAGE, &message_id, "message_read", json!({})).await;
            ok(json!({"message_id": message_id, "read": true, "record": record_json(&record)}))
        }
        Err(error) => map_error(error),
    }
}
async fn list_transcripts(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let conversations = match ledger.list(CONVERSATION, None, limit).await {
        Ok(conversations) => conversations,
        Err(error) => return map_error(error),
    };
    let messages = match ledger.list(MESSAGE, None, 500).await {
        Ok(messages) => messages,
        Err(error) => return map_error(error),
    };
    let rows: Vec<Value> = conversations
        .iter()
        .map(|conversation| {
            let id = conversation.record_id.as_str();
            let count = messages
                .iter()
                .filter(|message| {
                    message.body.get("conversation_id").and_then(Value::as_str) == Some(id)
                })
                .count();
            json!({
                "conversation_id": id,
                "peer_id": conversation.body.get("peer_id").cloned().unwrap_or(Value::Null),
                "state": conversation.state,
                "messages": count,
                "updated_at": conversation.updated_at,
            })
        })
        .collect();
    ok(json!({"transcripts": rows, "count": rows.len()}))
}

async fn search_transcripts(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let needle = match params.get("q") {
        Some(q) if !q.trim().is_empty() => q.trim().to_lowercase(),
        _ => return bad("`q` is required"),
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let messages = match ledger.list(MESSAGE, None, 500).await {
        Ok(messages) => messages,
        Err(error) => return map_error(error),
    };
    let hits: Vec<Value> = messages
        .iter()
        .filter(|message| {
            message
                .body
                .get("text")
                .and_then(Value::as_str)
                .map(|text| text.to_lowercase().contains(&needle))
                .unwrap_or(false)
        })
        .take(limit)
        .map(|message| {
            json!({
                "message_id": message.record_id,
                "conversation_id": message.body.get("conversation_id").cloned().unwrap_or(Value::Null),
                "peer_id": message.body.get("peer_id").cloned().unwrap_or(Value::Null),
                "text": message.body.get("text").cloned().unwrap_or(Value::Null),
                "created_at": message.body.get("created_at").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    ok(json!({
        "query": needle,
        "hits": hits,
        "count": hits.len(),
        "scan": "bounded to the newest 500 owner-scoped messages",
    }))
}

async fn transcript_analytics(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let conversations = match ledger.list(CONVERSATION, None, 500).await {
        Ok(rows) => rows.len(),
        Err(error) => return map_error(error),
    };
    let messages = match ledger.list(MESSAGE, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let mut by_peer: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_direction: BTreeMap<String, usize> = BTreeMap::new();
    let mut unread = 0usize;
    for message in &messages {
        if let Some(peer) = message.body.get("peer_id").and_then(Value::as_str) {
            *by_peer.entry(peer.to_owned()).or_default() += 1;
        }
        let direction = message
            .body
            .get("direction")
            .and_then(Value::as_str)
            .unwrap_or("outbound");
        *by_direction.entry(direction.to_owned()).or_default() += 1;
        if message.state != "read" && direction == "inbound" {
            unread += 1;
        }
    }
    ok(json!({
        "conversations": conversations,
        "messages": messages.len(),
        "unread_inbound": unread,
        "by_peer": by_peer,
        "by_direction": by_direction,
    }))
}

async fn get_transcript(
    State(state): State<AppState>,
    principal: Principal,
    Path(conversation_id): Path<String>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let conversation = match load(&ledger, CONVERSATION, &conversation_id).await {
        Ok(conversation) => conversation,
        Err(response) => return response,
    };
    match messages_for(&ledger, &conversation_id).await {
        Ok(messages) => ok(json!({
            "conversation": record_json(&conversation),
            "messages": messages,
            "count": messages.len(),
        })),
        Err(response) => response,
    }
}

async fn transcript_turn(
    State(state): State<AppState>,
    principal: Principal,
    Path((conversation_id, run_id)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CONVERSATION, &conversation_id).await {
        return response;
    }
    match messages_for(&ledger, &conversation_id).await {
        Ok(messages) => {
            let turn: Vec<Value> = messages
                .into_iter()
                .filter(|message| {
                    message.get("body").and_then(|body| body.get("run_id")).and_then(Value::as_str)
                        == Some(run_id.as_str())
                })
                .collect();
            ok(json!({
                "conversation_id": conversation_id,
                "run_id": run_id,
                "turn": turn,
                "count": turn.len(),
            }))
        }
        Err(response) => response,
    }
}

async fn transcript_trace(
    State(state): State<AppState>,
    principal: Principal,
    Path((conversation_id, run_id)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CONVERSATION, &conversation_id).await {
        return response;
    }
    match ledger.events(CONVERSATION, &conversation_id, 0, 500).await {
        Ok(events) => {
            let trace: Vec<Value> = events
                .iter()
                .filter(|event| {
                    event.body.get("run_id").and_then(Value::as_str) == Some(run_id.as_str())
                        || event.kind == "message_appended"
                })
                .map(super::event_json)
                .collect();
            ok(json!({
                "conversation_id": conversation_id,
                "run_id": run_id,
                "trace": trace,
                "count": trace.len(),
                "note": "journal events for this conversation; run-scoped filtering uses the event body",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn export_transcript(
    State(state): State<AppState>,
    principal: Principal,
    Path(conversation_id): Path<String>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let conversation = match load(&ledger, CONVERSATION, &conversation_id).await {
        Ok(conversation) => conversation,
        Err(response) => return response,
    };
    match messages_for(&ledger, &conversation_id).await {
        Ok(messages) => ok(json!({
            "format": "json",
            "exported_at": crate::routes::iso_now(),
            "conversation": record_json(&conversation),
            "messages": messages,
        })),
        Err(response) => response,
    }
}

async fn card_json(state: &AppState) -> Value {
    let identities = match state.peer_repository.as_ref() {
        Some(repository) => repository.list_peer_identities(1).await.ok(),
        None => None,
    };
    let identity = identities
        .as_ref()
        .and_then(|rows| rows.first())
        .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
        .unwrap_or(Value::Null);
    json!({
        "name": "phoenix",
        "protocol": "a2a",
        "version": env!("CARGO_PKG_VERSION"),
        "identity": identity,
        "capabilities": ["chat", "tools", "tasks"],
        "endpoints": {
            "a2a_cards": "/api/protocols/a2a/cards",
            "inbound_messages": "/api/peer-network/inbound/messages",
            "pairing": "/api/peer-network/pair",
        },
    })
}

async fn agent_card(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    ok(card_json(&state).await)
}

async fn agent_card_alias(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    ok(card_json(&state).await)
}

async fn remote_pair(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    let id = new_id("remote");
    let record = json!({
        "peer_id": peer_id,
        "address": body.get("address").cloned().unwrap_or(Value::Null),
        "state_only": true,
        "detail": "an outbound remote pairing handshake over the network is not wired; the request is recorded",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(REMOTE_PAIR, &id, "requested", record, Some(0)).await {
        Ok(record) => (
            axum::http::StatusCode::ACCEPTED,
            Json(json!({"pairing_request": id, "state": "requested", "state_only": true, "record": record_json(&record)})),
        )
            .into_response(),
        Err(error) => map_error(error),
    }
}

async fn inbound_message(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let peer_id = match required_str(&body, "peer_id") {
        Ok(peer_id) => peer_id,
        Err(response) => return response,
    };
    // A peer id is not a capability: only a paired peer may deliver a message.
    match repository.peer_pairing(&peer_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                axum::http::StatusCode::FORBIDDEN,
                Json(json!({"error": format!("peer `{peer_id}` is not paired with this installation")})),
            )
                .into_response()
        }
        Err(error) => return map_error(error),
    }
    let conversation_id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("conv"));
    let conversation = ledger.get(CONVERSATION, &conversation_id).await;
    match conversation {
        Ok(None) => {
            let record = json!({
                "conversation_id": conversation_id,
                "peer_id": peer_id,
                "participants": [],
                "created_at": crate::routes::iso_now(),
                "origin": "inbound",
            });
            if let Err(error) = ledger.put(CONVERSATION, &conversation_id, "open", record, Some(0)).await {
                return map_error(error);
            }
        }
        Ok(Some(existing)) => {
            if existing.body.get("peer_id").and_then(Value::as_str) != Some(peer_id.as_str()) {
                return conflict("this conversation belongs to a different peer");
            }
        }
        Err(error) => return map_error(error),
    }
    let mut inbound = body.clone();
    inbound["direction"] = json!("inbound");
    let (id, record) = match message_record(&conversation_id, &peer_id, &inbound) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.put(MESSAGE, &id, "unread", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_received",
                json!({"message_id": id, "peer_id": peer_id})).await;
            created(json!({"message": record_json(&record), "conversation_id": conversation_id}))
        }
        Err(error) => map_error(error),
    }
}