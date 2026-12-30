use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_security::identity::{Action, Principal, Resource};
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};
use phoenix_storage_surrealdb::{GroupEventRow, GroupMessageRow, GroupPresenceRow, GroupRow};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use phoenix_api_kernel::parity_helpers::{
    bad, created, ledger_for, map_error, new_id, not_found, ok, unprocessable,
};
use phoenix_api_kernel::AppState;
use super::supervision;

const CLAIMS: &str = "group_coordination_claim";

const CLAIM_PAGE: usize = 500;

const CLAIM_KINDS: [&str; 6] = ["file", "dir", "symbol", "task", "artifact", "requirement"];

const CLAIM_INTENTS: [&str; 3] = ["reading", "editing", "reviewing"];

const DEFAULT_TTL_SECONDS: f64 = 120.0;

const MAX_TTL_SECONDS: f64 = 3600.0;

const MAX_CLAIMS_PER_ROOM: usize = 400;

const MAX_CLAIMS_PER_BOT: usize = 25;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/groups/{name}/coordination",
            get(get_room_coordination),
        )
        .route("/api/groups/{name}/coordination/claims", post(create_claim))
        .route(
            "/api/groups/{name}/coordination/claims/{claim_id}/release",
            post(release_claim),
        )
        .route(
            "/api/groups/{name}/coordination/claims/{claim_id}/reclaim",
            post(reclaim_claim),
        )
        .route("/api/groups/{name}/reconcile", post(reconcile_room))
}

#[derive(Debug, Deserialize)]
pub struct ClaimRequest {
    pub holder: String,
    #[serde(default)]
    pub kind: Option<String>,
    pub subject: String,
    #[serde(default)]
    pub intent: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub ttl_seconds: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct ReleaseRequest {
    #[serde(default)]
    pub holder: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Deserialize)]
pub struct ReclaimRequest {
    pub holder: String,
    #[serde(default)]
    pub run_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReconcileRequest {
    #[serde(default)]
    pub actor: Option<String>,
}

async fn get_room_coordination(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    if let Err(response) = require(&state, &principal, Action::Read) {
        return response;
    }
    let group = match resolve_group(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    let (records, truncated) = match room_claims(&ledger, &group.id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let members = match state.groups().list_group_members(&group.id).await {
        Ok(members) => members,
        Err(error) => return map_error(error),
    };
    let presence = match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => presence,
        Err(error) => return map_error(error),
    };

    let now = supervision::timestamp_seconds();
    let claims: Vec<Value> = records
        .iter()
        .map(|record| claim_json(record, now))
        .collect();
    let live: Vec<Value> = claims
        .iter()
        .filter(|claim| claim.get("live").and_then(Value::as_bool) == Some(true))
        .cloned()
        .collect();
    let presence_by_bot: BTreeMap<&str, &GroupPresenceRow> = presence
        .iter()
        .map(|row| (row.bot_name.as_str(), row))
        .collect();

    let mut bots: Vec<String> = members
        .iter()
        .filter(|member| member.state == "active")
        .map(|member| member.bot_name.clone())
        .collect();
    for claim in &live {
        if let Some(holder) = claim.get("holder").and_then(Value::as_str) {
            if !bots.iter().any(|bot| bot == holder) {
                bots.push(holder.to_owned());
            }
        }
    }
    bots.sort();
    bots.dedup();

    let mut activity_by_bot = BTreeMap::new();
    let mut agents = Vec::with_capacity(bots.len());
    let mut by_activity = BTreeMap::<String, usize>::new();
    let mut by_tone = BTreeMap::<String, usize>::new();
    for bot in &bots {
        let held = claims_of_holder(&live, bot);
        let agent = agent_json(
            bot,
            &group.name,
            presence_by_bot.get(bot.as_str()).copied(),
            &held,
            now,
        );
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
        activity_by_bot.insert(bot.clone(), activity);
        agents.push(agent);
    }

    let conflicts = conflicts_json(&live, &activity_by_bot);
    let orphaned: Vec<Value> = claims
        .iter()
        .filter(|claim| claim.get("state").and_then(Value::as_str) == Some("orphaned"))
        .cloned()
        .collect();
    let direct_count = members
        .iter()
        .filter(|member| member.state == "active")
        .count();

    ok(json!({
        "ok": true,
        "room": group.name,
        "project_id": group.project_id,
        "count": agents.len(),
        "agents": agents,
        "by_activity": by_activity,
        "by_tone": by_tone,
        "claims": claims,
        "live_claim_count": live.len(),
        "conflicts": conflicts,
        "orphaned": orphaned,
        "direct_count": direct_count,
        "effective_count": bots.len(),
        "claims_truncated": truncated,
        "notes": {
            "effective_membership": "Phoenix serves direct group membership; Alpha's inherited and rule-matched members are not resolved.",
            "activity_evidence": "Activity is derived from recorded presence status and live claims. A bot that is silent reads `unknown`; `crashed` is only reported when a bot recorded that status.",
            "health_axis": "Health is reported only when a bot recorded one of Phoenix's health words, otherwise null.",
            "claim_expiry": "A claim past its TTL is projected as `expired`; the stored record is reconciled on its next write.",
        },
    }))
}

async fn create_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ClaimRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let holder = body.holder.trim().to_owned();
    if holder.is_empty() || holder.len() > 64 || holder.chars().any(char::is_control) {
        return unprocessable("holder must be 1-64 bytes and contain no control characters");
    }
    let kind = body
        .kind
        .as_deref()
        .unwrap_or("file")
        .trim()
        .to_ascii_lowercase();
    if !CLAIM_KINDS.contains(&kind.as_str()) {
        return unprocessable(format!("kind must be one of {}", CLAIM_KINDS.join(", ")));
    }
    let intent = body
        .intent
        .as_deref()
        .unwrap_or("editing")
        .trim()
        .to_ascii_lowercase();
    if !CLAIM_INTENTS.contains(&intent.as_str()) {
        return unprocessable(format!(
            "intent must be one of {}",
            CLAIM_INTENTS.join(", ")
        ));
    }
    let raw_subject = body.subject.trim().to_owned();
    if raw_subject.is_empty()
        || raw_subject.len() > 2_000
        || raw_subject.chars().any(char::is_control)
    {
        return unprocessable("subject must be 1-2000 bytes and contain no control characters");
    }
    let subject = match normalise_subject(&raw_subject, &kind) {
        Some(subject) if !subject.is_empty() => subject,
        _ => return unprocessable("a claim needs a non-empty subject"),
    };
    let detail = body.detail.clone().unwrap_or_default();
    if detail.len() > 500 {
        return unprocessable("detail must be at most 500 bytes");
    }
    if let Some(project_id) = body.project_id.as_deref() {
        if project_id.len() > 64 || project_id.chars().any(char::is_control) {
            return unprocessable(
                "project_id must be at most 64 bytes and contain no control characters",
            );
        }
        if let Some(bound) = group.project_id.as_deref() {
            if !project_id.is_empty() && project_id != bound {
                return unprocessable("project_id does not match the group's project");
            }
        }
    }
    if let Some(run_id) = body.run_id.as_deref() {
        if run_id.len() > 128 || run_id.chars().any(char::is_control) {
            return unprocessable(
                "run_id must be at most 128 bytes and contain no control characters",
            );
        }
    }
    let ttl = body.ttl_seconds.unwrap_or(DEFAULT_TTL_SECONDS);
    if !ttl.is_finite() || ttl <= 0.0 || ttl > MAX_TTL_SECONDS {
        return unprocessable("ttl_seconds must be greater than 0 and at most 3600");
    }
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);

    let now = supervision::timestamp_seconds();
    let records = match room_claims(&ledger, &group.id).await {
        Ok((records, _)) => records,
        Err(response) => return response,
    };
    let existing = records.iter().find(|record| {
        record.body.get("holder").and_then(Value::as_str) == Some(holder.as_str())
            && record.body.get("subject").and_then(Value::as_str) == Some(subject.as_str())
            && record.body.get("kind").and_then(Value::as_str) == Some(kind.as_str())
            && effective_state(&record.body, now) == "active"
    });

    let (claim_id, expected_version, created_at, event_kind) = match existing {
        Some(record) => (
            record.record_id.clone(),
            Some(record.version),
            record
                .body
                .get("created_at")
                .and_then(Value::as_f64)
                .unwrap_or(now),
            "claim_renewed",
        ),
        None => {
            let is_live = |record: &LedgerRecord| effective_state(&record.body, now) == "active";
            let live_in_room = records.iter().filter(|record| is_live(record)).count();
            if live_in_room >= MAX_CLAIMS_PER_ROOM {
                return unprocessable(format!(
                    "A room holds at most {MAX_CLAIMS_PER_ROOM} live claims."
                ));
            }
            let live_for_holder = records
                .iter()
                .filter(|record| {
                    is_live(record)
                        && record.body.get("holder").and_then(Value::as_str)
                            == Some(holder.as_str())
                })
                .count();
            if live_for_holder >= MAX_CLAIMS_PER_BOT {
                return unprocessable(format!(
                    "An agent holds at most {MAX_CLAIMS_PER_BOT} live claims; release one first."
                ));
            }
            (new_id("gclm"), Some(0), now, "claim_taken")
        }
    };
    let mut claim = json!({
        "claim_id": claim_id,
        "room_name": group.name,
        "group_id": group.id,
        "owner_id": phoenix_api_kernel::parity_helpers::owner(&principal),
        "holder": holder,
        "kind": kind,
        "subject": subject,
        "intent": intent,
        "detail": detail,
        "project_id": body.project_id.clone().filter(|value| !value.is_empty()),
        "run_id": body.run_id.clone().filter(|value| !value.is_empty()),
        "ttl_seconds": ttl,
        "created_at": created_at,
        "renewed_at": now,
        "expires_at": now + ttl,
        "state": "active",
        "orphaned_at": Value::Null,
        "orphan_evidence": Value::Null,
    });
    if let Some(record) = existing {
        if let Some(history) = record.body.get("reclaims") {
            claim["reclaims"] = history.clone();
        }
        if detail.is_empty() {
            if let Some(previous) = record.body.get("detail").and_then(Value::as_str) {
                claim["detail"] = json!(previous);
            }
        }
        if body
            .run_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .is_none()
        {
            claim["run_id"] = record.body.get("run_id").cloned().unwrap_or(Value::Null);
        }
    }
    match ledger
        .put_and_append_event(
            CLAIMS,
            &claim_id,
            "active",
            claim,
            expected_version,
            event_kind,
            json!({"holder": holder, "subject": subject, "kind": kind, "ttl_seconds": ttl}),
        )
        .await
    {
        Ok((record, _)) => created(json!({"ok": true, "claim": claim_json(&record, now)})),
        Err(error) => map_error(error),
    }
}

async fn release_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
    Json(body): Json<ReleaseRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    let record = match load_claim(&ledger, &claim_id, &group).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let now = supervision::timestamp_seconds();
    let owner_was = record
        .body
        .get("holder")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let requested = body
        .holder
        .as_deref()
        .unwrap_or("supervisor")
        .trim()
        .to_owned();
    if requested.len() > 64 || requested.chars().any(char::is_control) {
        return unprocessable("holder must be at most 64 bytes and contain no control characters");
    }
    let by = if body.force {
        "operator".to_owned()
    } else if requested == owner_was || requested == "supervisor" || requested == "operator" {
        requested.clone()
    } else {
        return phoenix_api_kernel::parity_helpers::conflict(format!(
            "not the holder: `{requested}` does not own this claim"
        ));
    };
    let mut claim = record.body.clone();
    claim["state"] = json!("released");
    claim["released_at"] = json!(now);
    claim["released_by"] = json!(by);
    match ledger
        .put_and_append_event(
            CLAIMS,
            &record.record_id,
            "released",
            claim,
            Some(record.version),
            "claim_released",
            json!({
                "by": by,
                "owner_was": owner_was,
                "force": body.force,
                "was": record.body.get("state").cloned().unwrap_or(Value::Null),
            }),
        )
        .await
    {
        Ok(_) => ok(json!({
            "ok": true,
            "released": true,
            "by": by,
            "claim_id": record.record_id,
            "owner_was": owner_was,
        })),
        Err(error) => map_error(error),
    }
}

async fn reclaim_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
    Json(body): Json<ReclaimRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let holder = body.holder.trim().to_owned();
    if holder.is_empty() || holder.len() > 64 || holder.chars().any(char::is_control) {
        return unprocessable("holder must be 1-64 bytes and contain no control characters");
    }
    if let Some(run_id) = body.run_id.as_deref() {
        if run_id.len() > 128 || run_id.chars().any(char::is_control) {
            return unprocessable(
                "run_id must be at most 128 bytes and contain no control characters",
            );
        }
    }
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    let record = match load_claim(&ledger, &claim_id, &group).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let now = supervision::timestamp_seconds();
    let state_name = effective_state(&record.body, now);
    if state_name != "orphaned" {
        return phoenix_api_kernel::parity_helpers::conflict(format!(
            "claim is '{state_name}', not orphaned; run reconcile first so the hand-off is recorded rather than assumed"
        ));
    }
    let from = record
        .body
        .get("holder")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let presence = match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => presence,
        Err(error) => return map_error(error),
    };
    let holder_state = presence
        .iter()
        .find(|row| row.bot_name == from)
        .map(|row| activity_from_presence(&row.status))
        .unwrap_or("unknown");
    if holder_state != "crashed" {
        return phoenix_api_kernel::parity_helpers::conflict(format!(
            "holder '{from}' is {holder_state}, not crashed; its claim may still be live work"
        ));
    }
    let ttl = DEFAULT_TTL_SECONDS;
    let mut claim = record.body.clone();
    let mut history = claim
        .get("reclaims")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    history.push(json!({"from": from, "to": holder, "at": now, "actor": "operator"}));
    claim["reclaims"] = json!(history);
    claim["holder"] = json!(holder);
    if let Some(run_id) = body
        .run_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        claim["run_id"] = json!(run_id);
    }
    claim["state"] = json!("active");
    claim["orphaned_at"] = Value::Null;
    claim["orphan_evidence"] = Value::Null;
    claim["renewed_at"] = json!(now);
    claim["expires_at"] = json!(now + ttl);
    let event = json!({"from": from, "to": holder, "run_id": body.run_id});
    match ledger
        .put_and_append_event(
            CLAIMS,
            &record.record_id,
            "active",
            claim,
            Some(record.version),
            "claim_reclaimed",
            event,
        )
        .await
    {
        Ok((record, _)) => ok(json!({
            "ok": true,
            "reclaimed": true,
            "claim": claim_json(&record, now),
            "from": from,
            "to": holder,
        })),
        Err(error) => map_error(error),
    }
}

async fn reconcile_room(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ReconcileRequest>,
) -> Response {
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name, &owner).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let actor = body
        .actor
        .as_deref()
        .unwrap_or("operator")
        .trim()
        .to_owned();
    if actor.is_empty() || actor.len() > 64 || actor.chars().any(char::is_control) {
        return unprocessable("actor must be 1-64 bytes and contain no control characters");
    }
    phoenix_api_kernel::require_ledger!(ledger, &state, &principal);
    let (records, _) = match room_claims(&ledger, &group.id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let presence = match state.groups().list_group_presence(&group.id).await {
        Ok(presence) => presence,
        Err(error) => return map_error(error),
    };
    let crashed: Vec<String> = {
        let mut crashed: Vec<String> = presence
            .iter()
            .filter(|row| activity_from_presence(&row.status) == "crashed")
            .map(|row| row.bot_name.clone())
            .collect();
        crashed.sort();
        crashed.dedup();
        crashed
    };

    let now = supervision::timestamp_seconds();
    let mut orphaned = Vec::new();
    for record in &records {
        if effective_state(&record.body, now) != "active" {
            continue;
        }
        let Some(holder) = record.body.get("holder").and_then(Value::as_str) else {
            continue;
        };
        if !crashed.iter().any(|bot| bot == holder) {
            continue;
        }
        let mut claim = record.body.clone();
        claim["state"] = json!("orphaned");
        claim["orphaned_at"] = json!(now);
        claim["orphan_evidence"] = json!({
            "reason": "presence_crashed",
            "source": "presence",
            "status": "crashed",
            "observed_at": now,
            "actor": actor,
        });
        match ledger
            .put_and_append_event(
                CLAIMS,
                &record.record_id,
                "orphaned",
                claim,
                Some(record.version),
                "claim_orphaned",
                json!({"holder": holder, "actor": actor, "reason": "holder recorded as crashed"}),
            )
            .await
        {
            Ok((record, _)) => orphaned.push(claim_json(&record, now)),
            Err(error) => {
                let lost_race = matches!(
                    &error,
                    phoenix_core::PhoenixError::Invalid(message)
                        if message.starts_with("version_conflict")
                );
                if !lost_race {
                    return map_error(error);
                }
            }
        }
    }

    let event_warning = state
        .groups()
        .append_group_event(&GroupEventRow {
            id: phoenix_core::EventId::new().to_string(),
            group_id: group.id.clone(),
            seq: 0,
            kind: "coordination.reconciled".into(),
            actor: Some(actor.clone()),
            message: Some(format!(
                "{} claim(s) orphaned after {} crashed holder(s) were recorded",
                orphaned.len(),
                crashed.len()
            )),
            payload: json!({"crashed": crashed, "orphaned": orphaned
                .iter()
                .filter_map(|claim| claim.get("claim_id").cloned())
                .collect::<Vec<_>>()})
            .to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
        .err()
        .map(|error| error.to_string());

    let (announced, announce_warning) = if orphaned.is_empty() {
        (0usize, None)
    } else {
        let content = format!(
            "Coordination reconciled by {actor}: {} claim(s) orphaned after {crashed}.",
            orphaned.len(),
            crashed = crashed.join(", ")
        );
        let written = state
            .groups()
            .insert_group_message(&GroupMessageRow {
                id: format!("gmsg_{}", uuid::Uuid::now_v7().simple()),
                group_id: group.id.clone(),
                from_bot: "system".into(),
                to_bot: None,
                kind: "system".into(),
                content,
                payload: json!({"kind": "coordination_reconciled", "actor": actor}).to_string(),
                correlation_id: None,
                reply_to: None,
                status: "unread".into(),
                pinned: false,
                read_at: None,
                acked_at: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await;
        match written {
            Ok(()) => (orphaned.len(), None),
            Err(error) => (0usize, Some(error.to_string())),
        }
    };

    ok(json!({
        "ok": true,
        "room": group.name,
        "crashed": crashed,
        "process_gone": [],
        "orphaned": orphaned,
        "announced": announced,
        "event_warning": event_warning,
        "announce_warning": announce_warning,
    }))
}

fn require(state: &AppState, principal: &Principal, action: Action) -> Result<(), Response> {
    phoenix_api_kernel::require_permission(state, principal, Resource::Threads, action)
}

async fn resolve_group(state: &AppState, name: &str, owner: &str) -> Result<GroupRow, Response> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad("room name must be 1-200 bytes"));
    }
    // `{name}` carries either the display name or the immutable room id
    // (`room_id` in the API payload); see `room_lookup`.
    match super::room_lookup::find_group(state, name, owner).await {
        Ok(Some(group)) => Ok(group),
        Ok(None) => Err(not_found(format!("Room '{name}'"))),
        Err(error) => Err(map_error(error)),
    }
}

async fn load_claim(
    ledger: &Arc<dyn CapabilityLedger>,
    claim_id: &str,
    group: &GroupRow,
) -> Result<LedgerRecord, Response> {
    let record = match ledger.get(CLAIMS, claim_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return Err(not_found(format!("claim `{claim_id}`"))),
        Err(error) => return Err(map_error(error)),
    };
    let room = record
        .body
        .get("room_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !room.eq_ignore_ascii_case(&group.name) {
        return Err(not_found(format!("claim `{claim_id}`")));
    }
    Ok(record)
}

async fn room_claims(
    ledger: &Arc<dyn CapabilityLedger>,
    group_id: &str,
) -> Result<(Vec<LedgerRecord>, bool), Response> {
    let records = match ledger.list(CLAIMS, None, CLAIM_PAGE).await {
        Ok(records) => records,
        Err(error) => return Err(map_error(error)),
    };
    let truncated = records.len() >= CLAIM_PAGE;
    let mut records: Vec<LedgerRecord> = records
        .into_iter()
        .filter(|record| record.body.get("group_id").and_then(Value::as_str) == Some(group_id))
        .collect();
    records.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok((records, truncated))
}

fn effective_state(body: &Value, now: f64) -> &'static str {
    let stored = body
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("active");
    match stored {
        "active" => {
            let expires_at = body
                .get("expires_at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if expires_at > now {
                "active"
            } else {
                "expired"
            }
        }
        "released" => "released",
        "orphaned" => "orphaned",
        _ => "unknown",
    }
}

fn claim_json(record: &LedgerRecord, now: f64) -> Value {
    let body = &record.body;
    let state_name = effective_state(body, now);
    let text = |value: &str| body.get(value).and_then(Value::as_str).map(str::to_owned);
    json!({
        "claim_id": record.record_id,
        "room_name": text("room_name").unwrap_or_default(),
        "holder": text("holder").unwrap_or_default(),
        "kind": text("kind").unwrap_or_else(|| "file".to_owned()),
        "subject": text("subject").unwrap_or_default(),
        "intent": text("intent").unwrap_or_else(|| "editing".to_owned()),
        "project_id": body.get("project_id").cloned().unwrap_or(Value::Null),
        "run_id": body.get("run_id").cloned().unwrap_or(Value::Null),
        "detail": text("detail").unwrap_or_default(),
        "created_at": body.get("created_at").cloned().unwrap_or(json!(0.0)),
        "renewed_at": body.get("renewed_at").cloned().unwrap_or(json!(0.0)),
        "expires_at": body.get("expires_at").cloned().unwrap_or(json!(0.0)),
        "state": state_name,
        "stored_state": record.state,
        "orphaned_at": body.get("orphaned_at").cloned().unwrap_or(Value::Null),
        "orphan_evidence": body.get("orphan_evidence").cloned().unwrap_or(Value::Null),
        "live": state_name == "active",
    })
}

fn claims_of_holder<'a>(live: &'a [Value], holder: &str) -> Vec<&'a Value> {
    live.iter()
        .filter(|claim| claim.get("holder").and_then(Value::as_str) == Some(holder))
        .collect()
}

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

fn tone_of(activity: &str) -> &'static str {
    match activity {
        "working" => "busy",
        "idle" => "ok",
        "blocked" | "unresponsive" => "warn",
        "crashed" => "bad",
        "offline" => "off",
        _ => "unknown",
    }
}

fn health_of(status: &str) -> Option<&'static str> {
    match status.trim().to_ascii_lowercase().as_str() {
        "healthy" => Some("healthy"),
        "stale" => Some("stale"),
        "stalled" => Some("stalled"),
        "sleeping" => Some("sleeping"),
        "dead" => Some("dead"),
        _ => None,
    }
}

fn parse_seconds(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.timestamp_millis() as f64 / 1000.0)
}

fn agent_json(
    bot: &str,
    room: &str,
    presence: Option<&GroupPresenceRow>,
    held: &[&Value],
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
    let heartbeat_at = presence.and_then(|row| parse_seconds(&row.last_seen_at));
    let claim_ids: Vec<&str> = held
        .iter()
        .filter_map(|claim| claim.get("claim_id").and_then(Value::as_str))
        .collect();
    let held_paths: Vec<&str> = held
        .iter()
        .filter(|claim| {
            matches!(
                claim.get("kind").and_then(Value::as_str),
                Some("file") | Some("dir") | Some("symbol")
            )
        })
        .filter_map(|claim| claim.get("subject").and_then(Value::as_str))
        .collect();
    let run_id = held
        .iter()
        .find_map(|claim| claim.get("run_id").and_then(Value::as_str));
    let since = held
        .iter()
        .filter_map(|claim| claim.get("created_at").and_then(Value::as_f64))
        .fold(heartbeat_at, |current, value| match current {
            Some(existing) => Some(existing.max(value)),
            None => Some(value),
        })
        .unwrap_or(0.0);
    let attributed_by = match source {
        "claim" => "claim",
        "heartbeat" | "health" => "heartbeat",
        _ => "unattributed",
    };
    let detail = match reason {
        "holds_live_claim" => format!(
            "holding {count} live claim(s) in {room}",
            count = held.len()
        ),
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
    json!({
        "bot_name": bot,
        "activity": activity,
        "detail": detail,
        "tone": tone_of(activity),
        "since": since,
        "run_id": run_id,
        "claim_ids": claim_ids,
        "held_paths": held_paths,
        "health": recorded.as_deref().and_then(health_of),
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

fn conflicts_json(live: &[Value], activity_by_bot: &BTreeMap<String, String>) -> Vec<Value> {
    let mut conflicts = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for (index, first) in live.iter().enumerate() {
        for second in live.iter().skip(index + 1) {
            let first_holder = first
                .get("holder")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let second_holder = second
                .get("holder")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if first_holder == second_holder {
                continue;
            }
            let first_kind = first.get("kind").and_then(Value::as_str).unwrap_or("file");
            let second_kind = second.get("kind").and_then(Value::as_str).unwrap_or("file");
            let first_subject = first
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let second_subject = second
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !subjects_overlap(first_kind, first_subject, second_kind, second_subject) {
                continue;
            }
            let mut key = [first_subject.to_owned(), second_subject.to_owned()];
            key.sort();
            if !seen.insert((key[0].clone(), key[1].clone())) {
                continue;
            }
            let mut holders = vec![first_holder.to_owned(), second_holder.to_owned()];
            holders.sort();
            holders.dedup();
            let mut states = Map::new();
            let mut dead: Vec<&str> = Vec::new();
            for holder in &holders {
                let state = activity_by_bot
                    .get(holder.as_str())
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_owned());
                if state == "crashed" {
                    dead.push(holder.as_str());
                }
                states.insert(holder.clone(), json!(state));
            }
            let reclaimable = !dead.is_empty();
            let subject = if first_subject == second_subject {
                first_subject.to_owned()
            } else {
                format!("{first_subject} + {second_subject}")
            };
            let kind = if first_kind == second_kind {
                first_kind.to_owned()
            } else {
                "mixed".to_owned()
            };
            let reason = |claim: &Value| {
                claim
                    .get("detail")
                    .and_then(Value::as_str)
                    .filter(|detail| !detail.is_empty())
                    .or_else(|| claim.get("intent").and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_owned()
            };
            let detail = if reclaimable {
                format!("{first_subject} and {second_subject} overlap; {} is crashed so it is available to take", dead[0])
            } else {
                format!("{} and {} both claim {subject}", holders[0], holders[1])
            };
            conflicts.push(json!({
                "subject": subject,
                "kind": kind,
                "holders": holders,
                "claim_ids": [
                    first.get("claim_id").cloned().unwrap_or(Value::Null),
                    second.get("claim_id").cloned().unwrap_or(Value::Null),
                ],
                "reasons": [reason(first), reason(second)],
                "states": states,
                "reclaimable": reclaimable,
                "dead_holder": dead.first().map(|holder| (*holder).to_owned()),
                "detail": detail,
            }));
        }
    }
    conflicts
}

fn covers(container: &str, child: &str) -> bool {
    if container.is_empty() || child.is_empty() {
        return false;
    }
    let mut prefix = container.trim_end_matches('/').to_owned();
    prefix.push('/');
    child.starts_with(&prefix)
}

fn subjects_overlap(a_kind: &str, a_subject: &str, b_kind: &str, b_subject: &str) -> bool {
    if a_subject.is_empty() || b_subject.is_empty() {
        return false;
    }
    if a_subject == b_subject {
        return true;
    }
    if a_kind == "dir" && covers(a_subject, b_subject) {
        return true;
    }
    if b_kind == "dir" && covers(b_subject, a_subject) {
        return true;
    }
    false
}

fn normalise_subject(subject: &str, kind: &str) -> Option<String> {
    let raw = subject.trim();
    if raw.is_empty() {
        return None;
    }
    if !matches!(kind, "file" | "dir" | "artifact") {
        return Some(raw.to_owned());
    }
    let unified = raw.replace('\\', "/");
    let absolute = unified.starts_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in unified.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if let Some(last) = segments.last() {
                    if *last != ".." {
                        segments.pop();
                    } else if !absolute {
                        segments.push("..");
                    }
                } else if !absolute {
                    segments.push("..");
                }
            }
            other => segments.push(other),
        }
    }
    let collapsed = segments.join("/");
    let result = if absolute {
        format!("/{collapsed}")
    } else {
        collapsed
    };
    if result.is_empty() || result == "." {
        return None;
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrecognised_presence_status_is_not_idle() {
        assert_eq!(activity_from_presence("teleporting"), "unknown");
        assert_eq!(activity_from_presence(""), "unknown");
        assert_eq!(activity_from_presence("online"), "idle");
        assert_eq!(activity_from_presence("CRASHED"), "crashed");
    }

    #[test]
    fn an_expired_claim_is_projected_as_expired() {
        let body = json!({"state": "active", "expires_at": 100.0});
        assert_eq!(effective_state(&body, 99.0), "active");
        assert_eq!(effective_state(&body, 101.0), "expired");
        assert_eq!(
            effective_state(&json!({"state": "orphaned", "expires_at": 1.0}), 100.0),
            "orphaned"
        );
    }

    #[test]
    fn a_conflict_needs_two_holders() {
        let claim = |holder: &str| json!({"claim_id": format!("c_{holder}"), "holder": holder, "subject": "src/lib.rs", "kind": "file"});
        let live = vec![claim("bot-a"), claim("bot-a")];
        assert!(conflicts_json(&live, &BTreeMap::new()).is_empty());
        let live = vec![claim("bot-a"), claim("bot-b")];
        let mut activity = BTreeMap::new();
        activity.insert("bot-a".to_owned(), "working".to_owned());
        activity.insert("bot-b".to_owned(), "crashed".to_owned());
        let conflicts = conflicts_json(&live, &activity);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["reclaimable"], json!(true));
        assert_eq!(conflicts[0]["dead_holder"], json!("bot-b"));
    }

    #[test]
    fn a_directory_claim_covers_the_subjects_beneath_it() {
        let claim = |holder: &str, kind: &str, subject: &str| json!({"claim_id": format!("c_{holder}"), "holder": holder, "kind": kind, "subject": subject});
        let live = vec![
            claim("bot-a", "dir", "src/api"),
            claim("bot-b", "file", "src/api/routes.py"),
        ];
        assert_eq!(conflicts_json(&live, &BTreeMap::new()).len(), 1);
        let live = vec![
            claim("bot-a", "file", "src/api/routes.py"),
            claim("bot-b", "dir", "src/api/"),
        ];
        assert_eq!(conflicts_json(&live, &BTreeMap::new()).len(), 1);
        let live = vec![
            claim("bot-a", "dir", "src/api"),
            claim("bot-b", "file", "src/web/routes.py"),
        ];
        assert!(conflicts_json(&live, &BTreeMap::new()).is_empty());
        let live = vec![
            claim("bot-a", "dir", "src/api"),
            claim("bot-b", "symbol", "src/api"),
        ];
        let conflicts = conflicts_json(&live, &BTreeMap::new());
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["kind"], json!("mixed"));
    }

    #[test]
    fn a_path_subject_collapses_to_one_spelling() {
        assert_eq!(
            normalise_subject("./src/a.py", "file").as_deref(),
            Some("src/a.py")
        );
        assert_eq!(
            normalise_subject("src\\api\\a.py", "file").as_deref(),
            Some("src/api/a.py")
        );
        assert_eq!(
            normalise_subject("src/api/", "dir").as_deref(),
            Some("src/api")
        );
        assert_eq!(
            normalise_subject("src/a/../b.py", "file").as_deref(),
            Some("src/b.py")
        );
        assert_eq!(
            normalise_subject("  AuthFlow.review  ", "symbol").as_deref(),
            Some("AuthFlow.review")
        );
        assert_eq!(normalise_subject(".", "file"), None);
        assert_eq!(normalise_subject("a/..", "file"), None);
        assert_eq!(normalise_subject("   ", "task"), None);
    }
}
