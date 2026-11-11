//! Group coordination: who is on what right now, and what is stuck.
//!
//! Alpha answers that question with five routes on the group prefix, and this
//! module is the Phoenix half of the same contract:
//!
//! * `GET  /api/groups/{name}/coordination` — activity, claims and conflicts in one read;
//! * `POST /api/groups/{name}/coordination/claims` — take or renew a claim;
//! * `POST /api/groups/{name}/coordination/claims/{claim_id}/release` — give one back;
//! * `POST /api/groups/{name}/coordination/claims/{claim_id}/reclaim` — take over a dead
//!   holder's work;
//! * `POST /api/groups/{name}/reconcile` — turn a crashed holder's claims into orphaned ones.
//!
//! Three rules this module keeps, because breaking any of them silently makes the
//! board lie:
//!
//! 1. **Activity and health stay two axes.** `activity` is what a bot is doing; `health`
//!    is whether it is answering. The payload carries both and never folds one into the
//!    other. A bot can be `blocked` and `healthy` at the same time.
//! 2. **Only a crash makes work reclaimable.** `unresponsive` may be a slow tool call.
//!    `reconcile` records what a crash proved (claims become `orphaned`); `reclaim` is the
//!    separate decision to hand that work to somebody else, and it requires *both* an
//!    orphaned claim and a holder that reads `crashed`.
//! 3. **A failed read throws.** No route here turns a storage error into an empty board.
//!
//! Storage. Claims are durable records in the owner-scoped SurrealDB capability ledger
//! (`group_coordination_claim`), with an append-only journal per claim, so this is not a
//! second SQLite surface. Roster, presence and the room event journal come from the
//! existing group repository (`GroupGraphRepository`). The ledger being absent is a hard
//! 503: a coordination board that cannot persist claims must say so rather than pretend
//! the room is quiet.
//!
//! Evidence. Phoenix has no crash detector and no per-bot heartbeat threshold, so this
//! module derives activity only from signals Phoenix actually stores: a bot's recorded
//! presence status, and the live claims it holds. `crashed` is reported **only** when a
//! bot recorded that status itself (or an operator recorded it for them) — never inferred
//! from silence. A member with no presence row and no claims reads `unknown` with the
//! evidence source `absent`, never `offline`, because "we did not look" and "it is gone"
//! are different facts.
//!
//! Alpha-faithful details kept deliberately: subjects are normalised before they are
//! stored (path kinds collapse `./a.py`, `src\a.py` and trailing separators into one
//! spelling, so two agents claiming one file meet in the conflict board instead of
//! slipping past each other); a room holds at most 400 live claims and one holder at
//! most 25, answered with Alpha's own wording; and a release accepts the holder,
//! `supervisor`, or `operator`, because the shared frontend's release call defaults to
//! `supervisor` and a stricter gate would turn every default release into a conflict.
//! Reclaiming is allowed to hand a claim back to its own holder: Alpha's store permits
//! it, and a crashed agent that restarted legitimately picks its own work back up.
//!
//! Two recorded differences from Alpha remain. Holder names keep Phoenix's
//! case-preserving bot identity rather than Alpha's lower-casing, so a claim always
//! groups with the roster name it was filed under. And activity evidence sourced from
//! the claim store reports `evidence.source = "claim"`, which is outside Alpha's
//! five-source vocabulary (`run_store`, `heartbeat`, `registry`, `health`, `absent`)
//! because Phoenix has no run-store read wired into this board yet; the frontend
//! renders the word verbatim, so nothing breaks, but the word is Phoenix's own.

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

use crate::routes::parity::{
    bad, created, ledger_for, map_error, new_id, not_found, ok, unprocessable,
};
use crate::AppState;

/// The ledger collection holding coordination claims.
const CLAIMS: &str = "group_coordination_claim";

/// Longest page of claims a single read returns. The ledger's own ceiling is 500.
const CLAIM_PAGE: usize = 500;

/// Alpha's claim kinds.
const CLAIM_KINDS: [&str; 6] = ["file", "dir", "symbol", "task", "artifact", "requirement"];

/// Alpha's claim intents.
const CLAIM_INTENTS: [&str; 3] = ["reading", "editing", "reviewing"];

/// Default claim lifetime, in seconds.
const DEFAULT_TTL_SECONDS: f64 = 120.0;

/// Longest accepted claim lifetime, in seconds.
const MAX_TTL_SECONDS: f64 = 3600.0;

/// Most live claims one room may hold at once. Alpha's flood ceiling; a claim
/// an agent never released must not be allowed to drown the board.
const MAX_CLAIMS_PER_ROOM: usize = 400;

/// Most live claims one holder may keep in one room. Alpha's ceiling, so one
/// agent cannot take every slot and lock its peers out of claiming anything.
const MAX_CLAIMS_PER_BOT: usize = 25;

/// The coordination routes.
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

/// Body of `POST /api/groups/{name}/coordination/claims`.
#[derive(Debug, Deserialize)]
pub struct ClaimRequest {
    /// The agent taking the claim. Never the operator.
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

/// Body of `POST /api/groups/{name}/coordination/claims/{claim_id}/release`.
#[derive(Debug, Deserialize)]
pub struct ReleaseRequest {
    #[serde(default)]
    pub holder: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// Body of `POST /api/groups/{name}/coordination/claims/{claim_id}/reclaim`.
#[derive(Debug, Deserialize)]
pub struct ReclaimRequest {
    pub holder: String,
    #[serde(default)]
    pub run_id: Option<String>,
}

/// Body of `POST /api/groups/{name}/reconcile`.
#[derive(Debug, Deserialize)]
pub struct ReconcileRequest {
    #[serde(default)]
    pub actor: Option<String>,
}

// ---- routes -----------------------------------------------------------------

/// One read that answers "who is working on what, and is anything wrong".
async fn get_room_coordination(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    if let Err(response) = require(&state, &principal, Action::Read) {
        return response;
    }
    let group = match resolve_group(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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

    let now = now_seconds();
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

    // Every direct member, plus any holder that still owns a claim in this room.
    // Dropping the second set would render a claim row whose holder has no agent
    // row, which reads as an unexplained claim rather than a stale membership.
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
        // Phoenix resolves direct membership only. Inherited and rule-matched
        // membership is not part of its group model, so the effective count is the
        // rows served here rather than a second, larger number the UI cannot explain.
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

/// Take or renew a claim.
async fn create_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ClaimRequest>,
) -> Response {
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name).await {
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
    // Alpha normalises path subjects before storing them, so `./a.py`, `a.py`
    // and a Windows-spelled path are one claim rather than three; the conflict
    // board can only see an overlap when the store agrees on the spelling.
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
        // A room that is bound to a project is the authority on which project its
        // claims belong to. A room with no project binding records whatever the caller
        // supplied, because Phoenix has nothing to contradict it with.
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };

    let now = now_seconds();
    // A claim is identified by (room, holder, kind, subject): the same holder
    // asking again for the same work renews its claim instead of stacking a
    // second row on it. Only a *live* claim is a renewal target — an expired or
    // orphaned one is not, so re-claiming that work creates a fresh claim and
    // the old row's state keeps telling its own story. That is Alpha's rule,
    // and it is what keeps an orphaned claim from being silently reactivated
    // around the reclaim gate.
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
            // Alpha's flood ceilings, checked only on the create path: a
            // renewal never consumes a slot, but a new claim cannot take the
            // room's last one. Counting runs over the visible newest-500
            // records, so a page that has truncated cannot see every live
            // claim; the board discloses that bound and this gate is
            // best-effort against it.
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
        "owner_id": crate::routes::parity::owner(&principal),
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
        // Keep the hand-off history a renewal must not erase: a claim that has
        // been reclaimed before still owes the board that lineage.
        if let Some(history) = record.body.get("reclaims") {
            claim["reclaims"] = history.clone();
        }
        // A renewal that does not say more keeps what it said before: Alpha
        // overwrites detail and run_id only when the renewal supplies them, so
        // a pulse renewing a claim cannot blank the context it recorded.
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

/// Give a claim back.
async fn release_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
    Json(body): Json<ReleaseRequest>,
) -> Response {
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name).await {
        Ok(group) => group,
        Err(response) => return response,
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load_claim(&ledger, &claim_id, &group).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let now = now_seconds();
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
    // Alpha's store lets the holder, `supervisor`, or the operator release, and
    // the shared frontend's release call defaults `holder` to `supervisor` — so
    // a stricter gate here would turn every default release into a conflict.
    // A forced release is the operator's, and it is reported as such rather than
    // passed off as the holder's own decision.
    let by = if body.force {
        "operator".to_owned()
    } else if requested == owner_was || requested == "supervisor" || requested == "operator" {
        requested.clone()
    } else {
        return crate::routes::parity::conflict(format!(
            "not the holder: `{requested}` does not own this claim"
        ));
    };
    // Any recorded state may be released, matching Alpha's store: an operator
    // declining an orphaned claim, or re-releasing a released one, is a real
    // hand-off decision, not a state error. The claim's prior state travels in
    // the journal event either way.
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

/// Take over a confirmed-dead holder's claim.
async fn reclaim_claim(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, claim_id)): Path<(String, String)>,
    Json(body): Json<ReclaimRequest>,
) -> Response {
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name).await {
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load_claim(&ledger, &claim_id, &group).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let now = now_seconds();
    let state_name = effective_state(&record.body, now);
    if state_name != "orphaned" {
        // A hand-off is a decision; a crash is evidence. Reclaiming a live claim
        // would be a silent steal, which is the failure this layer exists to stop.
        return crate::routes::parity::conflict(format!(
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
        return crate::routes::parity::conflict(format!(
            "holder '{from}' is {holder_state}, not crashed; its claim may still be live work"
        ));
    }
    // Alpha's store lets the holder reclaim its own claim: a crashed agent that
    // restarted legitimately picks its own work back up, and refusing that would
    // force a phantom second holder onto work that was never handed away.
    let ttl = DEFAULT_TTL_SECONDS;
    let mut claim = record.body.clone();
    // The hand-off history travels with the claim, so a board that shows the new
    // holder can also explain where the work came from.
    let mut history = claim
        .get("reclaims")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    history.push(json!({"from": from, "to": holder, "at": now, "actor": "operator"}));
    claim["reclaims"] = json!(history);
    claim["holder"] = json!(holder);
    // A supplied run id re-points the claim at the new holder's run; without one
    // the recorded run id is kept, because clearing it would erase the only
    // pointer to the work being handed over.
    if let Some(run_id) = body
        .run_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        claim["run_id"] = json!(run_id);
    }
    claim["state"] = json!("active");
    // Alpha clears the orphan bookkeeping on reclaim: the hand-off is recorded in
    // the reclaims history and the journal, and a claim that is active again must
    // not still read as orphaned on the board.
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

/// Turn a crashed holder's claims into orphaned ones, and say what moved.
async fn reconcile_room(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<ReconcileRequest>,
) -> Response {
    if let Err(response) = require(&state, &principal, Action::Write) {
        return response;
    }
    let group = match resolve_group(&state, &name).await {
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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

    let now = now_seconds();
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
        // `reason` is the machine word a client can assert on, in the shape
        // Alpha's orphan evidence uses; the remaining keys are Phoenix's own
        // account of where that verdict came from.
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
            // A concurrent renew or release wins the race; the claim is then not ours
            // to orphan, and reporting it as done would be a lie.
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

    // The room's own audit journal is the existing group repository, so the decision
    // is visible to `GET /api/groups/{name}/events` and not buried in the ledger.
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

    // Announcing is a write to the room transcript. A failed announcement is reported
    // as `announced: 0` with the reason, never rounded up to "done". Alpha counts one
    // announcement per orphaned claim; Phoenix posts a single transcript message for
    // the batch, so when that message lands every orphan was announced and the count
    // is the orphan count — and when it fails, nothing was.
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
        // Phoenix has no process-liveness evidence: nothing here can prove a pid
        // is gone, so the list Alpha fills from process exits is always empty and
        // the field travels only to keep the receipt's shape.
        "process_gone": [],
        "orphaned": orphaned,
        "announced": announced,
        "event_warning": event_warning,
        "announce_warning": announce_warning,
    }))
}

// ---- helpers ----------------------------------------------------------------

/// `Threads:Read` for the board, `Threads:Write` for every claim decision.
fn require(state: &AppState, principal: &Principal, action: Action) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Threads, action)
}

/// Resolve a room by name, or the 404 Alpha answers with.
async fn resolve_group(state: &AppState, name: &str) -> Result<GroupRow, Response> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad("room name must be 1-200 bytes"));
    }
    match state.groups().get_group_by_name(name).await {
        Ok(Some(group)) => Ok(group),
        Ok(None) => Err(not_found(format!("Room '{name}'"))),
        Err(error) => Err(map_error(error)),
    }
}

/// Load one claim and prove it belongs to this room.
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
        // Answering 404 rather than 403 keeps one room's claim ids from being probed
        // through another room's URL.
        return Err(not_found(format!("claim `{claim_id}`")));
    }
    Ok(record)
}

/// Every claim recorded for one room, oldest first, plus whether the page was cut.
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

/// The claim state including TTL expiry, which is projected rather than rewritten.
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

/// The public `WorkClaim` projection of a ledger record.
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
        // The stored state and the projected one differ only for a lapsed claim, and
        // the projection is what the caller must render.
        "state": state_name,
        "stored_state": record.state,
        "orphaned_at": body.get("orphaned_at").cloned().unwrap_or(Value::Null),
        "orphan_evidence": body.get("orphan_evidence").cloned().unwrap_or(Value::Null),
        "live": state_name == "active",
    })
}

/// The live claims one bot holds.
fn claims_of_holder<'a>(live: &'a [Value], holder: &str) -> Vec<&'a Value> {
    live.iter()
        .filter(|claim| claim.get("holder").and_then(Value::as_str) == Some(holder))
        .collect()
}

/// Alpha's activity word for a presence status recorded in this room.
///
/// An unrecognised status is `unknown`, never `idle`: Phoenix writes the status it is
/// given, so a status it does not understand is not evidence of anything.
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

/// The badge tone Alpha's model maps each activity to.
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

/// The health axis, which is only reported when a bot recorded a health word.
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

/// Epoch seconds from a stored RFC-3339 timestamp.
fn parse_seconds(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.timestamp_millis() as f64 / 1000.0)
}

/// Now, in epoch seconds, matching Alpha's `time.time()` contract.
fn now_seconds() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

/// One agent row: the two axes, the claims it holds, and the evidence for the word.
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
    // A recorded verdict about the process itself outranks a claim: a crashed bot may
    // still hold a claim, and reporting it as `working` would hide the crash.
    let (activity, source, reason) = match mapped {
        "crashed" => ("crashed", "health", "presence_crashed"),
        "unresponsive" => ("unresponsive", "heartbeat", "presence_unresponsive"),
        "blocked" => ("blocked", "heartbeat", "presence_blocked"),
        // A recorded `offline` outranks a claim: a bot that said it is not running is
        // not working just because a claim row still names it. `reconcile` turns those
        // leftover claims into orphaned ones instead of relabelling the bot.
        "offline" => ("offline", "heartbeat", "presence_offline"),
        "working" => ("working", "heartbeat", "presence_working"),
        // No verdict about the process, so a live claim is the evidence we do have.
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

/// Soft conflicts: overlapping live claims held by different agents, computed
/// pairwise like Alpha's `detect_soft_conflicts`.
///
/// Three exclusions, each of which would otherwise train agents to ignore the
/// signal: one agent holding two overlapping claims is reasoning about work it
/// already owns, so that is never a conflict; two claims of one subject by the
/// same holder are that agent's own bookkeeping; and a claim pair only meets
/// when their subjects overlap, where a `dir` claim covers the subjects beneath
/// it in both directions. A conflict never blocks a write; it is reported so
/// the board can show it. It is `reclaimable` only when one of the two holders
/// recorded a crash — `unresponsive` may be a slow tool call, and taking that
/// work would hand live work away.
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
            // One subject of overlap renders once; two different subjects render
            // as the pair Alpha's board shows, so `src/a + src/b` reads as one
            // overlap rather than two unrelated rows.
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

/// Whether a directory claim covers a subject beneath it.
///
/// A path that equals the container *is* the container, so exact matches are
/// handled before this is consulted; the trailing separators are folded so
/// `src/api/` and `src/api` cover the same children.
fn covers(container: &str, child: &str) -> bool {
    if container.is_empty() || child.is_empty() {
        return false;
    }
    let mut prefix = container.trim_end_matches('/').to_owned();
    prefix.push('/');
    child.starts_with(&prefix)
}

/// Whether two claim subjects overlap: exact for every kind, plus a `dir`
/// claim covering nested subjects in both directions, matching Alpha's rule
/// so a claim and a lock-style reader can never disagree about coverage.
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

/// Collapse a path subject to one canonical spelling, mirroring Alpha's
/// `normalise_subject`.
///
/// `./a.py`, `src\a.py`-style Windows separators and trailing slashes are the
/// same file as their plain spelling; a store that treats them as three
/// silently lets two agents claim one file. Non-path kinds (`symbol`, `task`,
/// `requirement`) are identifiers rather than paths and are only stripped.
/// `None` means the subject carried no work after normalisation (`"."`,
/// `"a/.."`), which Alpha refuses with a 422.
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
                // `..` cannot climb past the root of an absolute path; on a
                // relative one it stays literal at the top, which is what
                // posixpath.normpath does too.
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
        // A file under a claimed directory overlaps it.
        let live = vec![
            claim("bot-a", "dir", "src/api"),
            claim("bot-b", "file", "src/api/routes.py"),
        ];
        assert_eq!(conflicts_json(&live, &BTreeMap::new()).len(), 1);
        // Coverage runs in both directions.
        let live = vec![
            claim("bot-a", "file", "src/api/routes.py"),
            claim("bot-b", "dir", "src/api/"),
        ];
        assert_eq!(conflicts_json(&live, &BTreeMap::new()).len(), 1);
        // A sibling path is not covered.
        let live = vec![
            claim("bot-a", "dir", "src/api"),
            claim("bot-b", "file", "src/web/routes.py"),
        ];
        assert!(conflicts_json(&live, &BTreeMap::new()).is_empty());
        // Different kinds of the same subject render as `mixed`.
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
        // Non-path kinds are identifiers and keep their spelling.
        assert_eq!(
            normalise_subject("  AuthFlow.review  ", "symbol").as_deref(),
            Some("AuthFlow.review")
        );
        // A subject that normalises to nothing carries no work.
        assert_eq!(normalise_subject(".", "file"), None);
        assert_eq!(normalise_subject("a/..", "file"), None);
        assert_eq!(normalise_subject("   ", "task"), None);
    }
}
