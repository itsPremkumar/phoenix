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
//! * inbound HTTP and WebSocket messages require an active pairing bearer whose
//!   digest is stored in SurrealDB; the claimed sender must match the bearer.
//! * every route is owner-scoped through `Principal`; a peer id is not a capability.
//! * the agent card and peer transport ingress are public mounts, as remote
//!   installations cannot hold a Phoenix browser session. Mutating ingress still
//!   requires its independent pairing credential.

use std::collections::BTreeMap;

use axum::extract::{ws::{Message, WebSocketUpgrade}, Path, Query, State};
use axum::body::to_bytes;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::{CapabilityLedger, LedgerRecord};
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
const MAX_PEER_TEXT_BYTES: usize = 20_000;
const MAX_PEER_PAYLOAD_BYTES: usize = 256 * 1024;
const MAX_PEER_RECIPIENTS: usize = 50;
const MAX_PEER_ID_BYTES: usize = 128;
const PEER_MESSAGE_KINDS: &[&str] = &[
    "chat",
    "hello",
    "capabilities",
    "ping",
    "pong",
    "task_request",
    "task_accept",
    "task_reject",
    "task_progress",
    "task_result",
    "status",
    "question",
    "answer",
    "review_request",
    "review_result",
    "file_offer",
    "file_request",
    "capability_summary",
    "typing",
    "presence",
    "reaction",
    "message_edit",
    "message_delete",
    "receipt",
    "goodbye",
];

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
        .route("/api/peer-network/ws", get(peer_websocket))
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

fn record_view(record: &LedgerRecord) -> Value {
    let mut value = match record.body.as_object() {
        Some(_) => record.body.clone(),
        None => json!({}),
    };
    value["id"] = json!(record.record_id.as_str());
    value["collection"] = json!(record.collection.as_str());
    value["state"] = json!(record.state.as_str());
    value["version"] = json!(record.version);
    let created_at = value
        .get("created_at")
        .cloned()
        .unwrap_or_else(|| json!(record.created_at.as_str()));
    value["created_at"] = created_at;
    value["updated_at"] = json!(record.updated_at.as_str());
    // Keep the original ledger envelope for clients already using Phoenix's
    // generic capability-record shape while exposing domain fields at top level
    // for the typed peer-network frontend client.
    value["body"] = record.body.clone();
    value
}

fn conversation_view(record: &LedgerRecord) -> Value {
    let mut value = record_view(record);
    if value.get("status").is_none() {
        value["status"] = json!(record.state.as_str());
    }
    value
}

fn message_view(record: &LedgerRecord) -> Value {
    let mut value = record_view(record);
    value["status"] = json!(record.state.as_str());
    if value.get("message_id").is_none() {
        value["message_id"] = json!(record.record_id.as_str());
    }
    if value.get("recipients").is_none() {
        value["recipients"] = json!([]);
    }
    if value.get("payload").is_none() {
        value["payload"] = json!({});
    }
    if value.get("deliveries").is_none() {
        value["deliveries"] = json!([]);
    }
    value
}

fn valid_peer_id(peer_id: &str) -> bool {
    !peer_id.is_empty()
        && peer_id.len() <= MAX_PEER_ID_BYTES
        && peer_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
}

fn conversation_id_for(mode: &str, participants: &[String]) -> String {
    let mut participants = participants.to_vec();
    participants.sort();
    let key = format!("{mode}|{}", participants.join(","));
    let digest = Sha256::digest(key.as_bytes());
    format!("conv_{mode}_{}", &hex::encode(digest)[..24])
}

fn parse_peer_ids(value: Option<&Value>, field: &str, allow_empty: bool) -> Result<Vec<String>, Response> {
    let Some(Value::Array(values)) = value else {
        return match value {
            None if allow_empty => Ok(Vec::new()),
            None => Err(bad(format!("`{field}` is required"))),
            Some(_) => Err(bad(format!("`{field}` must be an array of peer identifiers"))),
        };
    };
    if values.len() > MAX_PEER_RECIPIENTS || (!allow_empty && values.is_empty()) {
        let range = if allow_empty {
            format!("between 0 and {MAX_PEER_RECIPIENTS}")
        } else {
            format!("between 1 and {MAX_PEER_RECIPIENTS}")
        };
        return Err(bad(format!(
            "`{field}` must contain {range} entries"
        )));
    }
    let mut unique: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        let Some(peer_id) = value.as_str() else {
            return Err(bad(format!("each `{field}` entry must be a string")));
        };
        let peer_id = peer_id.trim();
        if !valid_peer_id(peer_id) {
            return Err(bad(format!("each `{field}` entry must be a valid peer identifier")));
        }
        if !unique.iter().any(|existing| existing.as_str() == peer_id) {
            unique.push(peer_id.to_owned());
        }
    }
    if !allow_empty && unique.is_empty() {
        return Err(bad(format!("`{field}` must contain at least one peer identifier")));
    }
    Ok(unique)
}

fn outbound_message_body(
    body: &Value,
    local_sender: &str,
    peer_id: &str,
    conversation: &Value,
) -> Result<Value, Response> {
    if !body.is_object() {
        return Err(bad("the peer message request must be a JSON object"));
    }
    let participants = match conversation.get("participants") {
        Some(value) => parse_peer_ids(Some(value), "participants", false)?,
        None => vec![peer_id.to_owned()],
    };
    let requested = parse_peer_ids(body.get("recipients"), "recipients", true)?;
    let recipients = if requested.is_empty() {
        participants
    } else {
        if requested
            .iter()
            .any(|recipient| !participants.iter().any(|participant| participant == recipient))
        {
            return Err(bad("all message recipients must be participants in the conversation"));
        }
        requested
    };
    let recipients: Vec<String> = recipients
        .into_iter()
        .filter(|recipient| recipient.as_str() != local_sender)
        .collect();
    if recipients.is_empty() {
        return Err(bad("a message must have at least one recipient other than its sender"));
    }
    let mut message = body.clone();
    message["sender_id"] = json!(local_sender);
    message["direction"] = json!("outbound");
    message["recipients"] = json!(recipients);
    Ok(message)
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
        Ok(pairing) => {
            let owner_id = crate::memory_owner_for_principal(&principal);
            if let Err(error) = repository
                .bind_peer_conversation_owner(&peer_id, &owner_id)
                .await
            {
                return map_error(error);
            }
            created(json!({"pairing": pairing}))
        }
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
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let owner_id = crate::memory_owner_for_principal(&principal);
    match repository
        .create_peer_invite("peer", Some(&owner_id), 3_600)
        .await
    {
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
        Ok((invite, pairing)) => {
            if let Err(error) = repository.bind_peer_inbound_token(&peer_id, &code).await {
                let _ = repository.revoke_peer_pairing(&peer_id).await;
                return unavailable(&format!(
                    "the invite was consumed, but its bearer could not be stored; the pairing was revoked: {error}"
                ));
            }
            ok(json!({"invite": invite, "pairing": pairing}))
        }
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
    let mut participants = match body.get("participants") {
        Some(value) => match parse_peer_ids(Some(value), "participants", false) {
            Ok(participants) => participants,
            Err(response) => return response,
        },
        None => match body.get("peer_id").and_then(Value::as_str) {
            Some(peer_id) if valid_peer_id(peer_id.trim()) => vec![peer_id.trim().to_owned()],
            Some(_) => return bad("`peer_id` must be a valid peer identifier"),
            None => return bad("`participants` is required"),
        },
    };
    let local_id = crate::memory_owner_for_principal(&principal);
    if !participants.iter().any(|participant| participant == &local_id) {
        participants.push(local_id.clone());
    }
    if participants.len() > MAX_PEER_RECIPIENTS {
        return bad(format!(
            "a conversation supports at most {MAX_PEER_RECIPIENTS} participants including the local agent"
        ));
    }
    if !participants.iter().any(|participant| participant != &local_id) {
        return bad("a peer conversation requires at least one remote peer");
    }
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("direct")
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        mode.as_str(),
        "direct" | "one_to_many" | "many_to_one" | "many_to_many" | "broadcast" | "inbox"
    ) {
        return bad("`mode` is not a supported peer conversation mode");
    }
    if (mode == "direct" && participants.len() != 2)
        || (mode != "inbox" && participants.len() < 2)
    {
        return bad("the selected mode does not support this number of participants");
    }
    let title = body
        .get("title")
        .or_else(|| body.get("topic"))
        .and_then(Value::as_str)
        .unwrap_or("Peer conversation")
        .trim();
    if title.is_empty() || title.len() > 200 {
        return bad("`title` must contain between 1 and 200 UTF-8 bytes");
    }
    let metadata = match body.get("metadata") {
        None => json!({}),
        Some(Value::Object(_)) => body["metadata"].clone(),
        Some(_) => return bad("`metadata` must be a JSON object"),
    };
    let id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| conversation_id_for(&mode, &participants));
    if id.trim().is_empty() || id.len() > MAX_PEER_ID_BYTES {
        return bad(format!(
            "`conversation_id` must contain between 1 and {MAX_PEER_ID_BYTES} bytes"
        ));
    }
    let primary_peer = participants
        .iter()
        .find(|participant| *participant != &local_id)
        .cloned()
        .unwrap_or_default();
    let record = json!({
        "conversation_id": id,
        "peer_id": primary_peer,
        "mode": mode,
        "title": title,
        "status": "open",
        "participants": participants.clone(),
        "metadata": metadata,
        "created_at": crate::routes::iso_now(),
        "updated_at": crate::routes::iso_now(),
    });
    match ledger.put(CONVERSATION, &id, "open", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &id, "conversation_opened",
                json!({"participants": participants, "mode": mode})).await;
            created(conversation_view(&record))
        }
        Err(error) => match ledger.get(CONVERSATION, &id).await {
            Ok(Some(existing)) => {
                let existing_participants = existing
                    .body
                    .get("participants")
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let mut requested_members = participants.clone();
                let mut stored_members = existing_participants;
                requested_members.sort();
                stored_members.sort();
                if requested_members == stored_members
                    && existing.body.get("mode").and_then(Value::as_str) == Some(mode.as_str())
                {
                    created(conversation_view(&existing))
                } else {
                    conflict("the deterministic conversation id is already in use")
                }
            }
            Ok(None) => map_error(error),
            Err(read_error) => map_error(read_error),
        },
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
            let conversations: Vec<Value> = rows.iter().map(conversation_view).collect();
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
            let mut value = conversation_view(&record);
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
            let mut value = message_view(&record);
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
    if !body.is_object() {
        return Err(bad("the peer message request must be a JSON object"));
    }
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| body.get("body").and_then(Value::as_str))
        .or_else(|| body.get("content").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    if text.len() > MAX_PEER_TEXT_BYTES {
        return Err(bad(format!(
            "`text` must not exceed {MAX_PEER_TEXT_BYTES} UTF-8 bytes"
        )));
    }
    let kind = body
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("chat")
        .trim()
        .to_ascii_lowercase();
    if !PEER_MESSAGE_KINDS.contains(&kind.as_str()) {
        return Err(bad("`kind` is not a supported peer message kind"));
    }
    let payload = match body.get("payload") {
        None => json!({}),
        Some(Value::Object(_)) => body["payload"].clone(),
        Some(_) => return Err(bad("`payload` must be a JSON object")),
    };
    let payload_bytes = match serde_json::to_vec(&payload) {
        Ok(bytes) => bytes,
        Err(_) => return Err(bad("`payload` must be valid JSON")),
    };
    if payload_bytes.len() > MAX_PEER_PAYLOAD_BYTES {
        return Err(bad(format!(
            "`payload` must not exceed {MAX_PEER_PAYLOAD_BYTES} serialized bytes"
        )));
    }
    let recipients = match parse_peer_ids(body.get("recipients"), "recipients", true) {
        Ok(recipients) => recipients,
        Err(response) => return Err(response),
    };
    let direction = body
        .get("direction")
        .and_then(Value::as_str)
        .unwrap_or("outbound");
    if !matches!(direction, "inbound" | "outbound") {
        return Err(bad("`direction` must be `inbound` or `outbound`"));
    }
    let idempotency_key = match body.get("idempotency_key") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if !value.trim().is_empty() && value.len() <= 256 => {
            Some(value.as_str())
        }
        Some(_) => return Err(bad("`idempotency_key` must be a non-empty string of at most 256 bytes")),
    };
    let supplied_id = body
        .get("message_id")
        .or_else(|| body.get("id"))
        .and_then(Value::as_str);
    let id = match (supplied_id, direction, idempotency_key) {
        (Some(id), _, _) => id.to_owned(),
        (None, "outbound", Some(key)) => {
            let seed = format!("peer-message-idempotency:{key}");
            format!("msg_idem_{}", hex::encode(Sha256::digest(seed.as_bytes())))
        }
        _ => new_id("msg"),
    };
    if id.trim().is_empty() || id.len() > 128 {
        return Err(bad("`message_id` must contain between 1 and 128 bytes"));
    }
    let sender_id = body
        .get("sender_id")
        .and_then(Value::as_str)
        .unwrap_or(peer_id)
        .trim();
    if sender_id.is_empty()
        || sender_id.len() > MAX_PEER_ID_BYTES
        || !sender_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
    {
        return Err(bad("`sender_id` must be a valid peer identifier"));
    }
    if !valid_peer_id(peer_id.trim()) {
        return Err(bad("`peer_id` must be a valid peer identifier"));
    }
    if conversation_id.trim().is_empty() || conversation_id.len() > MAX_PEER_ID_BYTES {
        return Err(bad(format!(
            "`conversation_id` must contain between 1 and {MAX_PEER_ID_BYTES} bytes"
        )));
    }
    let reply_to = match body.get("reply_to") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(value)) if !value.trim().is_empty() && value.len() <= MAX_PEER_ID_BYTES => {
            json!(value)
        }
        Some(_) => return Err(bad(format!(
            "`reply_to` must be a non-empty string of at most {MAX_PEER_ID_BYTES} bytes"
        ))),
    };
    let idempotency_key = idempotency_key.map_or(Value::Null, |key| json!(key));
    let record = json!({
        "message_id": id,
        "conversation_id": conversation_id,
        "peer_id": peer_id,
        "sender_id": sender_id,
        "recipients": recipients,
        "kind": kind,
        "payload": payload,
        "direction": direction,
        "role": body.get("role").and_then(Value::as_str).unwrap_or("operator"),
        "text": text,
        "run_id": body.get("run_id").cloned().unwrap_or(Value::Null),
        "reply_to": reply_to,
        "idempotency_key": idempotency_key,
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
    let local_sender = crate::memory_owner_for_principal(&principal);
    let message_body = match outbound_message_body(&body, &local_sender, &peer_id, &conversation.body) {
        Ok(message) => message,
        Err(response) => return response,
    };
    let (id, record) = match message_record(&conversation_id, &peer_id, &message_body) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.get(MESSAGE, &id).await {
        Ok(Some(existing))
            if message_body
                .get("idempotency_key")
                .and_then(Value::as_str)
                .is_some_and(|key| {
                    existing.body.get("idempotency_key").and_then(Value::as_str) == Some(key)
                }) =>
        {
            let mut response = message_view(&existing);
            response["message"] = record_view(&existing);
            response["conversation_id"] = json!(conversation_id);
            return ok(response);
        }
        Ok(Some(_)) => return conflict("a peer message already uses this message identifier"),
        Ok(None) => {}
        Err(error) => return map_error(error),
    }
    match ledger.put(MESSAGE, &id, "unread", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_appended",
                json!({"message_id": id})).await;
            let mut response = message_view(&record);
            response["message"] = record_view(&record);
            created(response)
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
    let local_sender = crate::memory_owner_for_principal(&principal);
    let conversation_id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let peer_id = body
        .get("peer_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (conversation_id, peer_id, conversation_body, new_conversation) = match (conversation_id, peer_id) {
        (Some(conversation_id), peer) => {
            let conversation = match load(&ledger, CONVERSATION, &conversation_id).await {
                Ok(conversation) => conversation,
                Err(response) => return response,
            };
            let peer_id = match peer.or_else(|| {
                conversation
                    .body
                    .get("peer_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }) {
                Some(peer_id) if valid_peer_id(peer_id.trim()) => peer_id,
                _ => return bad("the conversation has no valid paired peer identifier"),
            };
            (conversation_id, peer_id, conversation.body, None)
        }
        (None, Some(peer_id)) => {
            if !valid_peer_id(peer_id.trim()) {
                return bad("`peer_id` must be a valid peer identifier");
            }
            let participants = vec![local_sender.clone(), peer_id.clone()];
            let id = conversation_id_for("direct", &participants);
            let record = json!({
                "conversation_id": id,
                "peer_id": peer_id,
                "mode": "direct",
                "title": "Peer conversation",
                "status": "open",
                "participants": participants,
                "metadata": {},
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
                "auto_created": true,
            });
            match ledger.get(CONVERSATION, &id).await {
                Ok(Some(existing)) => (id, peer_id, existing.body, None),
                Ok(None) => (id, peer_id, record.clone(), Some(record)),
                Err(error) => return map_error(error),
            }
        }
        (None, None) => {
            let recipients = match parse_peer_ids(body.get("recipients"), "recipients", false) {
                Ok(recipients) => recipients,
                Err(response) => return response,
            };
            if recipients.len() + 1 > MAX_PEER_RECIPIENTS {
                return bad(format!(
                    "a conversation supports at most {MAX_PEER_RECIPIENTS} participants including the local agent"
                ));
            }
            let mut participants = Vec::with_capacity(recipients.len() + 1);
            participants.push(local_sender.clone());
            participants.extend(recipients.iter().cloned());
            let mode = body
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or(if participants.len() == 2 { "direct" } else { "many_to_many" })
                .trim()
                .to_ascii_lowercase();
            if !matches!(
                mode.as_str(),
                "direct" | "one_to_many" | "many_to_one" | "many_to_many" | "broadcast" | "inbox"
            ) {
                return bad("`mode` is not a supported peer conversation mode");
            }
            if (mode == "direct" && participants.len() != 2)
                || (mode != "inbox" && participants.len() < 2)
            {
                return bad("the selected mode does not support this number of participants");
            }
            let title = body
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Peer conversation")
                .trim();
            if title.is_empty() || title.len() > 200 {
                return bad("`title` must contain between 1 and 200 UTF-8 bytes");
            }
            let id = conversation_id_for(&mode, &participants);
            let peer_id = recipients[0].clone();
            let record = json!({
                "conversation_id": id,
                "peer_id": peer_id,
                "mode": mode,
                "title": title,
                "status": "open",
                "participants": participants,
                "metadata": {},
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
                "auto_created": true,
            });
            match ledger.get(CONVERSATION, &id).await {
                Ok(Some(existing)) => (id, peer_id, existing.body, None),
                Ok(None) => (id, peer_id, record.clone(), Some(record)),
                Err(error) => return map_error(error),
            }
        }
    };

    let message_body = match outbound_message_body(&body, &local_sender, &peer_id, &conversation_body) {
        Ok(message) => message,
        Err(response) => return response,
    };
    let (id, record) = match message_record(&conversation_id, &peer_id, &message_body) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.get(MESSAGE, &id).await {
        Ok(Some(existing)) => {
            if message_body
                .get("idempotency_key")
                .and_then(Value::as_str)
                .is_some_and(|key| {
                    existing.body.get("idempotency_key").and_then(Value::as_str) == Some(key)
                })
            {
                let mut response = message_view(&existing);
                response["message"] = record_view(&existing);
                response["conversation_id"] = json!(conversation_id);
                return ok(response);
            }
            return conflict("a peer message already uses this message identifier");
        }
        Ok(None) => {}
        Err(error) => return map_error(error),
    }
    if let Some(conversation) = new_conversation {
        if let Err(error) = ledger
            .put(CONVERSATION, &conversation_id, "open", conversation, Some(0))
            .await
        {
            return map_error(error);
        }
    }
    match ledger.put(MESSAGE, &id, "unread", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_appended",
                json!({"message_id": id})).await;
            let mut response = message_view(&record);
            response["message"] = record_view(&record);
            response["conversation_id"] = json!(conversation_id);
            created(response)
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
        let mut value = json!({
            "message_id": message_id,
            "read": true,
            "changed": false,
            "record": record_view(&message),
        });
        let mut message_value = message_view(&message);
        message_value["read"] = json!(true);
        value["message"] = message_value;
        return ok(value);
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
            let mut message = message_view(&record);
            message["read"] = json!(true);
            let mut response = json!({
                "message_id": message_id,
                "read": true,
                "record": record_view(&record),
            });
            response["message"] = message;
            ok(response)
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
    _principal: Principal,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !body.is_object() {
        return bad("the inbound peer envelope must be a JSON object");
    }
    // The sender field is message data, not an authentication mechanism. Alpha's
    // peer transport authenticates every HTTP delivery with this shared pairing
    // bearer; resolve it before trusting the claimed sender or writing anything.
    let token = match headers
        .get("x-alpha-peer-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(token) => token,
        None => {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "X-Alpha-Peer-Token is required"})),
            )
                .into_response()
        }
    };
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let peer_id = body
        .get("peer_id")
        .or_else(|| body.get("sender_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|peer_id| valid_peer_id(peer_id));
    let Some(peer_id) = peer_id else {
        return bad("`sender_id` or `peer_id` must identify the paired peer");
    };
    let authenticated_peer = match repository.peer_for_inbound_token(token).await {
        Ok(Some(peer_id)) => peer_id,
        Ok(None) => {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "the peer bearer is invalid, expired or revoked"})),
            )
                .into_response()
        }
        Err(error) => return map_error(error),
    };
    if authenticated_peer != peer_id {
        return (
            axum::http::StatusCode::FORBIDDEN,
            Json(json!({"error": "the envelope sender does not match the authenticated peer"})),
        )
            .into_response();
    }
    if let Some(sender_id) = body.get("sender_id").and_then(Value::as_str) {
        if sender_id.trim() != peer_id {
            return (
                axum::http::StatusCode::FORBIDDEN,
                Json(json!({"error": "the envelope sender does not match the paired peer"})),
            )
                .into_response();
        }
    }
    if let Some(protocol) = body.get("protocol").and_then(Value::as_str) {
        if protocol != "alpha-a2a" {
            return bad("unsupported peer message protocol");
        }
    }
    if let Some(version) = body.get("protocol_version").and_then(Value::as_str) {
        if version != "1.0" {
            return bad("unsupported peer message protocol version");
        }
    }
    let owner_id = match repository.peer_conversation_owner(peer_id).await {
        Ok(Some(owner_id)) => owner_id,
        Ok(None) => "local-user".to_owned(),
        Err(error) => return map_error(error),
    };
    let ledger = match state.capability_ledger.as_ref() {
        Some(ledger) => ledger.scoped_to(&owner_id),
        None => {
            return unavailable(
                "the durable capability ledger is not configured; select SurrealDB as the primary engine",
            )
        }
    };
    // Token resolution is constrained to active pairings by the durable
    // repository. A separate claimed-id pairing check would not authenticate it.
    let mut inbound = body.clone();
    inbound["direction"] = json!("inbound");
    let local_id = owner_id;
    let conversation_id = body
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| conversation_id_for("inbox", std::slice::from_ref(&local_id)));
    let (id, message) = match message_record(&conversation_id, peer_id, &inbound) {
        Ok(pair) => pair,
        Err(response) => return response,
    };
    match ledger.get(MESSAGE, &id).await {
        Ok(Some(existing))
            if existing.body.get("sender_id").and_then(Value::as_str) == Some(peer_id) =>
        {
            let mut response = message_view(&existing);
            response["message"] = record_view(&existing);
            response["conversation_id"] = json!(conversation_id);
            response["duplicate"] = json!(true);
            return ok(response);
        }
        Ok(Some(_)) => return conflict("the inbound message identifier is already in use"),
        Ok(None) => {}
        Err(error) => return map_error(error),
    }
    let conversation = ledger.get(CONVERSATION, &conversation_id).await;
    match conversation {
        Ok(None) => {
            let record = json!({
                "conversation_id": conversation_id,
                "peer_id": peer_id,
                "mode": "inbox",
                "title": "Peer inbox",
                "status": "open",
                "participants": [local_id, peer_id],
                "metadata": {"origin": "inbound"},
                "created_at": crate::routes::iso_now(),
                "updated_at": crate::routes::iso_now(),
            });
            if let Err(error) = ledger.put(CONVERSATION, &conversation_id, "open", record, Some(0)).await {
                return map_error(error);
            }
        }
        Ok(Some(existing)) => {
            let existing_peer = existing.body.get("peer_id").and_then(Value::as_str);
            let is_inbox = existing.body.get("mode").and_then(Value::as_str) == Some("inbox")
                || (existing.body.get("mode").is_none()
                    && existing.body.get("origin").and_then(Value::as_str) == Some("inbound"));
            let mut participants = existing
                .body
                .get("participants")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let legacy_single_peer = existing_peer == Some(peer_id);
            if !is_inbox
                && !participants.iter().any(|participant| participant.as_str() == peer_id)
                && !legacy_single_peer
            {
                return conflict("this conversation does not include the sending peer");
            }
            let mut changed = false;
            if is_inbox || legacy_single_peer {
                for participant in [&local_id, peer_id] {
                    if !participants.iter().any(|existing| existing.as_str() == participant) {
                        if participants.len() >= MAX_PEER_RECIPIENTS {
                            return conflict("the peer inbox has reached its participant limit");
                        }
                        participants.push(participant.to_owned());
                        changed = true;
                    }
                }
            }
            if changed || (legacy_single_peer && existing.body.get("mode").is_none()) {
                let mut updated = existing.body.clone();
                let title = updated
                    .get("title")
                    .cloned()
                    .unwrap_or_else(|| json!("Peer inbox"));
                updated["mode"] = json!("inbox");
                updated["title"] = title;
                updated["status"] = json!(existing.state.as_str());
                updated["participants"] = json!(participants);
                updated["updated_at"] = json!(crate::routes::iso_now());
                if let Err(error) = ledger
                    .put(CONVERSATION, &conversation_id, &existing.state, updated, Some(existing.version))
                    .await
                {
                    return map_error(error);
                }
            }
        }
        Err(error) => return map_error(error),
    }
    match ledger.put(MESSAGE, &id, "unread", message, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, CONVERSATION, &conversation_id, "message_received",
                json!({"message_id": id, "peer_id": peer_id})).await;
            let mut response = message_view(&record);
            response["message"] = record_view(&record);
            response["conversation_id"] = json!(conversation_id);
            created(response)
        }
        Err(error) => map_error(error),
    }
}

/// Alpha-compatible authenticated WebSocket ingress. The token is checked before
/// the upgrade is accepted; every envelope then follows the same bounded,
/// deduplicated persistence path as HTTP and receives an acknowledgement only
/// after the durable write succeeds.
async fn peer_websocket(
    State(state): State<AppState>,
    principal: Principal,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let token = match headers
        .get("x-alpha-peer-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(token) => token.to_owned(),
        None => {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "X-Alpha-Peer-Token is required"})),
            )
                .into_response()
        }
    };
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let peer_id = match repository.peer_for_inbound_token(&token).await {
        Ok(Some(peer_id)) => peer_id,
        Ok(None) => {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                Json(json!({"error": "the peer bearer is invalid, expired or revoked"})),
            )
                .into_response()
        }
        Err(error) => return map_error(error),
    };

    upgrade.on_upgrade(move |mut socket| async move {
        let connected = json!({"type": "connected", "peer_id": peer_id}).to_string();
        if socket.send(Message::Text(connected.into())).await.is_err() {
            return;
        }
        while let Some(frame) = socket.recv().await {
            let text = match frame {
                Ok(Message::Text(text)) => text.to_string(),
                Ok(Message::Ping(payload)) => {
                    if socket.send(Message::Pong(payload)).await.is_err() {
                        return;
                    }
                    continue;
                }
                Ok(Message::Close(_)) | Err(_) => return,
                Ok(Message::Binary(_)) => {
                    let error = json!({"type": "error", "detail": "peer messages must be JSON text frames"}).to_string();
                    if socket.send(Message::Text(error.into())).await.is_err() {
                        return;
                    }
                    continue;
                }
                Ok(Message::Pong(_)) => continue,
            };
            if text.len() > MAX_PEER_PAYLOAD_BYTES + MAX_PEER_TEXT_BYTES + 16 * 1024 {
                let error = json!({"type": "error", "detail": "peer envelope exceeds the configured size limit"}).to_string();
                if socket.send(Message::Text(error.into())).await.is_err() {
                    return;
                }
                continue;
            }
            let envelope: Value = match serde_json::from_str(&text) {
                Ok(envelope) if envelope.is_object() => envelope,
                _ => {
                    let error = json!({"type": "error", "detail": "peer envelope must be a JSON object"}).to_string();
                    if socket.send(Message::Text(error.into())).await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            let mut peer_headers = HeaderMap::new();
            if let Ok(value) = token.parse() {
                peer_headers.insert("x-alpha-peer-token", value);
            }
            let response = inbound_message(
                State(state.clone()),
                principal.clone(),
                peer_headers,
                Json(envelope),
            )
            .await;
            let status = response.status();
            let body = match to_bytes(response.into_body(), MAX_PEER_PAYLOAD_BYTES + MAX_PEER_TEXT_BYTES + 16 * 1024).await {
                Ok(body) => body,
                Err(error) => {
                    let message = json!({"type": "error", "detail": format!("could not read persisted message response: {error}")}).to_string();
                    if socket.send(Message::Text(message.into())).await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            let result: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let message = if status.is_success() {
                json!({"type": "ack", "message_id": result.get("message_id").cloned().unwrap_or(Value::Null)})
            } else {
                json!({"type": "error", "detail": result.get("error").or_else(|| result.get("detail")).cloned().unwrap_or_else(|| json!(status.to_string()))})
            }
            .to_string();
            if socket.send(Message::Text(message.into())).await.is_err() {
                return;
            }
        }
    })
}
