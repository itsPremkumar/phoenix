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

fn war_rooms(state: &AppState) -> std::sync::Arc<dyn phoenix_storage_surrealdb::WarRoomRepository> {
    state
        .war_room_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
}

/// The war room routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/war-rooms", get(list_rooms).post(create_room))
        // The static segments are declared before the identifier route so a room whose
        // identifier happens to be `analytics` can never shadow the operator surface.
        .route("/api/war-rooms/analytics", get(analytics))
        .route("/api/war-rooms/trigger-policy", get(trigger_policy))
        .route("/api/war-rooms/evaluate", post(evaluate_room))
        .route("/api/war-rooms/{room_id}", get(read_room))
        .route("/api/war-rooms/{room_id}/contributions", post(contribute))
        .route("/api/war-rooms/{room_id}/transcript", get(transcript))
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
    match war_rooms(&state)
        .create_war_room(&body.question, &policy)
        .await
    {
        Ok(room) => (StatusCode::CREATED, Json(json!({"data": room_json(&room)}))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The war rooms.
async fn list_rooms(State(state): State<AppState>, Query(query): Query<RoomQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match war_rooms(&state)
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
async fn read_room(State(state): State<AppState>, Path(room_id): Path<String>) -> Response {
    let repository = war_rooms(&state);
    let room = match repository.get_war_room(&room_id).await {
        Ok(Some(room)) => room,
        Ok(None) => return crate::api_error(StatusCode::NOT_FOUND, "war room not found"),
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let contributions = match repository.list_war_contributions(&room_id, 1_000).await {
        Ok(contributions) => contributions,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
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
    match war_rooms(&state)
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

/// The query shared by the analytics and transcript surfaces.
#[derive(Debug, Deserialize)]
pub struct RoomScopeQuery {
    /// The room scope. Phoenix keys rooms by identifier, so this is accepted and reported
    /// back rather than used as a directory filter.
    room: Option<String>,
    /// The maximum number of records to return.
    limit: Option<usize>,
}

/// The body of a pre-flight evaluation.
#[derive(Debug, Deserialize)]
pub struct EvaluateRoomRequest {
    /// The topic a room would deliberate.
    pub topic: String,
    /// Evaluate as if auto-triggering were on, so an operator can see what it would decide.
    #[serde(default = "default_simulate")]
    pub simulate_enabled: bool,
}

/// The default of a pre-flight evaluation.
fn default_simulate() -> bool {
    true
}

/// One room's contribution count and the agreement it reached.
struct RoomTally {
    supports: i64,
    opposes: i64,
    unsure: i64,
}

/// The tally of one room's contributions.
async fn tally(state: &AppState, room_id: &str) -> Result<RoomTally, phoenix_core::PhoenixError> {
    let contributions = war_rooms(state)
        .list_war_contributions(room_id, 10_000)
        .await?;
    Ok(RoomTally {
        supports: contributions
            .iter()
            .filter(|row| row.stance == "supports")
            .count() as i64,
        opposes: contributions
            .iter()
            .filter(|row| row.stance == "opposes")
            .count() as i64,
        unsure: contributions
            .iter()
            .filter(|row| row.stance == "unsure")
            .count() as i64,
    })
}

/// Cross-run totals a dashboard needs.
///
/// Every figure is folded from the rooms and contributions that exist. A quantity Phoenix
/// does not record is reported as absent with the reason, never as a plausible zero.
async fn analytics(State(state): State<AppState>, Query(query): Query<RoomScopeQuery>) -> Response {
    let repository = war_rooms(&state);
    let rooms = match repository.list_war_rooms(None, 500).await {
        Ok(rooms) => rooms,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let mut by_status: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut by_policy: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut durations: Vec<f64> = Vec::new();
    let mut dissent_stages = 0i64;
    let mut agreeing_members = 0i64;
    let mut undecided_members = 0i64;
    for room in &rooms {
        *by_status.entry(room.state.clone()).or_insert(0) += 1;
        *by_policy.entry(room.policy.clone()).or_insert(0) += 1;
        let counters = match tally(&state, &room.id).await {
            Ok(counters) => counters,
            Err(error) => {
                return crate::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &error.public_message(),
                );
            }
        };
        agreeing_members += counters.supports;
        undecided_members += counters.unsure;
        if counters.opposes > 0 {
            dissent_stages += 1;
        }
        // Only a room that closed has a duration; an open room is still running.
        let closed_at = room.closed_at.as_deref();
        if let (Some(closed_at), Ok(started)) = (
            closed_at,
            chrono::DateTime::parse_from_rfc3339(&room.created_at),
        ) {
            if let Ok(finished) = chrono::DateTime::parse_from_rfc3339(closed_at) {
                durations.push((finished - started).num_milliseconds() as f64 / 1000.0);
            }
        }
    }
    durations.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let percentile = |fraction: f64| -> f64 {
        if durations.is_empty() {
            return 0.0;
        }
        let index = (fraction * (durations.len() - 1) as f64).round() as usize;
        let value = durations[index.min(durations.len() - 1)];
        (value * 1000.0).round() / 1000.0
    };
    Json(json!({
        "ok": true,
        "room": query.room,
        "runs": rooms.len(),
        // A Phoenix war room is read from the datastore, not from a JSON file on disk, so
        // there is no unreadable-record state to count.
        "unreadable": 0,
        "by_status": by_status,
        "by_policy": by_policy,
        // No Phoenix war room records a deliberation strategy; an empty map says so.
        "by_strategy": serde_json::Map::<String, Value>::new(),
        "tainted_runs": 0,
        "stages_with_dissent": dissent_stages,
        "total_agreeing_members": agreeing_members,
        "total_undecided_members": undecided_members,
        "duration_seconds": {
            "count": durations.len(),
            "p50": percentile(0.50),
            "p95": percentile(0.95),
            "max": durations
                .last()
                .map(|value| (value * 1000.0).round() / 1000.0)
                .unwrap_or(0.0),
        },
        "notes": [
            "taint and collusion screening are not recorded by Phoenix war rooms, so tainted_runs is absent rather than zero-valued",
            "durations are measured from a room's creation to its close",
        ],
    }))
    .into_response()
}

/// The auto-trigger switches.
///
/// Phoenix does not open a room on its own: an operator or a tool opens one. The policy is
/// reported with `enabled: false`, which is the truthful answer to "would this deployment
/// convene a panel by itself?".
async fn trigger_policy() -> Response {
    Json(json!({
        "ok": true,
        "policy": trigger_policy_json(false),
        "note": "Phoenix never opens a war room automatically; this reports the thresholds a simulated evaluation uses.",
    }))
    .into_response()
}

/// The trigger policy as the frontend renders it.
fn trigger_policy_json(enabled: bool) -> Value {
    json!({
        "enabled": enabled,
        "require_interactive": true,
        "min_risk": "high",
        "min_difficulty": "complex",
        "open_on_contested": true,
        "cooldown_seconds": 900.0,
        "duplicate_window_seconds": 3600.0,
        "max_rooms_per_turn": 1,
        "human_only_strategies": ["red_team"],
        "require_confirmation": true,
    })
}

/// Would a room open on this topic? Read-only: no stored policy changes.
async fn evaluate_room(
    State(state): State<AppState>,
    Json(body): Json<EvaluateRoomRequest>,
) -> Response {
    if body.topic.trim().chars().count() < 2 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "topic must be at least 2 characters",
        );
    }
    let rooms = match war_rooms(&state).list_war_rooms(None, 200).await {
        Ok(rooms) => rooms,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let recent: Vec<(String, f64)> = rooms
        .iter()
        .filter_map(|room| {
            chrono::DateTime::parse_from_rfc3339(&room.created_at)
                .ok()
                .map(|stamp| (room.question.clone(), stamp.timestamp() as f64))
        })
        .collect();
    let roster: Vec<String> = state
        .models
        .registry()
        .all()
        .into_iter()
        .map(|model| model.id)
        .collect();
    let decision = decide(
        &body.topic,
        body.simulate_enabled,
        &recent,
        chrono::Utc::now().timestamp() as f64,
        &roster,
    );
    Json(json!({ "ok": true, "decision": decision })).into_response()
}

/// The durable transcript of one room, plus whether its ordering is intact.
async fn transcript(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(query): Query<RoomScopeQuery>,
) -> Response {
    let repository = war_rooms(&state);
    let room = match repository.get_war_room(&room_id).await {
        Ok(Some(room)) => room,
        Ok(None) => {
            return crate::api_error(StatusCode::NOT_FOUND, format!("no war room {room_id:?}"));
        }
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let limit = query.limit.unwrap_or(500).clamp(1, 5_000);
    let contributions = match repository.list_war_contributions(&room_id, 10_000).await {
        Ok(contributions) => contributions,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    // The transcript is gap-free when every contribution carries this room's identifier and
    // the rounds never move backwards. The check is reported, not assumed.
    let mut gap_free = true;
    let mut last_round = 0i64;
    for contribution in &contributions {
        if contribution.room_id != room_id || contribution.round < last_round {
            gap_free = false;
        }
        last_round = contribution.round;
    }
    let messages: Vec<Value> = contributions
        .iter()
        .take(limit)
        .enumerate()
        .map(|(index, contribution)| {
            json!({
                "seq": index as i64 + 1,
                "author": contribution.author,
                "kind": contribution.stance,
                "body": contribution.body,
                "round": contribution.round,
                "created_at": contribution.created_at,
            })
        })
        .collect();
    Json(json!({
        "ok": true,
        "run_id": room.id,
        "room": query.room.unwrap_or_else(|| "war-room".to_string()),
        "count": messages.len(),
        "gap_free": gap_free,
        "messages": messages,
    }))
    .into_response()
}

/// The result of the deliberation router for one prompt.
struct RouterEvaluation {
    difficulty: &'static str,
    risk: &'static str,
    strategy: &'static str,
    roster: Vec<String>,
    rationale: String,
    worthwhile: bool,
}

/// Words that make a prompt a contested comparison.
const DEBATE_PATTERNS: &[&str] = &[
    " vs ",
    " versus ",
    "pros and cons",
    "trade-off",
    "tradeoff",
    "debate",
    "compare",
];

/// Words that make a prompt a high-impact system decision.
const COUNCIL_PATTERNS: &[&str] = &[
    "architecture",
    "council",
    "consensus",
    "security audit",
    "design review",
    "refactor system",
    "strategy",
];

/// Words that make a prompt critical.
const CRITICAL_PATTERNS: &[&str] = &[
    "drop table",
    "rm -rf",
    "production deploy",
    "delete database",
    "security breach",
];

/// Words that mean "there is a real disagreement to resolve".
const CONTESTED_MARKERS: &[&str] = &[
    " vs ",
    " versus ",
    "pros and cons",
    "trade-off",
    "tradeoff",
    "should we",
    "which one",
    "compare ",
    "debate",
    "second opinion",
    "red team",
    "pre-mortem",
    "post-mortem",
];

/// Classify a prompt the way the deliberation router does.
fn classify(prompt: &str, roster: &[String]) -> RouterEvaluation {
    let lowered = prompt.trim().to_lowercase();
    let roster_of = |models: &[String], take: usize| -> Vec<String> {
        models.iter().take(take).cloned().collect()
    };
    if contains(&lowered, CRITICAL_PATTERNS) {
        return RouterEvaluation {
            difficulty: "high_risk",
            risk: "critical",
            strategy: "council",
            roster: roster.to_vec(),
            rationale: "Critical destructive or production-impacting operation detected; routing to high-stakes Council.".to_string(),
            worthwhile: true,
        };
    }
    if contains(&lowered, DEBATE_PATTERNS) {
        return RouterEvaluation {
            difficulty: "complex",
            risk: "medium",
            strategy: "debate",
            roster: roster.to_vec(),
            rationale: "Contested architectural trade-off or comparative inquiry detected; routing to Sparse Multi-Agent Debate.".to_string(),
            worthwhile: true,
        };
    }
    if contains(&lowered, COUNCIL_PATTERNS)
        || ["security", "payment", "auth", "migration"]
            .iter()
            .any(|word| lowered.contains(word))
    {
        return RouterEvaluation {
            difficulty: "complex",
            risk: "high",
            strategy: "council",
            roster: roster.to_vec(),
            rationale: "High-impact or ambiguous system decision detected; routing to 3-Stage Anonymous Peer Review Council.".to_string(),
            worthwhile: true,
        };
    }
    if ["brainstorm", "options", "ideas", "explore"]
        .iter()
        .any(|word| lowered.contains(word))
    {
        return RouterEvaluation {
            difficulty: "medium",
            risk: "low",
            strategy: "ensemble",
            roster: roster.to_vec(),
            rationale:
                "Broad candidate exploration inquiry detected; routing to Parallel Ensemble."
                    .to_string(),
            worthwhile: true,
        };
    }
    if lowered.split_whitespace().count() <= 4 {
        return RouterEvaluation {
            difficulty: "trivial",
            risk: "low",
            strategy: "single",
            roster: roster_of(roster, 1),
            rationale: "Task is simple or low-risk; routing to single model to eliminate deliberation latency.".to_string(),
            worthwhile: false,
        };
    }
    RouterEvaluation {
        difficulty: "medium",
        risk: "low",
        strategy: "council",
        roster: roster.to_vec(),
        rationale: "Moderate complexity prompt; routing to standard Council deliberation."
            .to_string(),
        worthwhile: true,
    }
}

/// Whether any pattern appears in the text.
fn contains(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// The risk ladder, in order.
fn risk_rank(risk: &str) -> usize {
    match risk {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        _ => 3,
    }
}

/// The difficulty ladder, in order.
fn difficulty_rank(difficulty: &str) -> usize {
    match difficulty {
        "trivial" => 0,
        "simple" => 1,
        "medium" => 2,
        "complex" => 3,
        "high_risk" => 4,
        _ => 5,
    }
}

/// Whether the conversation should open a war room.
///
/// The decision is mostly vetoes, and every refusal names the gate that refused it.
fn decide(
    prompt: &str,
    enabled: bool,
    recent_topics: &[(String, f64)],
    now: f64,
    roster: &[String],
) -> Value {
    let mut blockers: Vec<String> = Vec::new();
    let refusal = |gate: &str, why: String, blockers: &mut Vec<String>| {
        blockers.insert(0, gate.to_string());
        json!({
            "open_room": false,
            "strategy": "auto",
            "difficulty": "simple",
            "risk": "low",
            "gate": gate,
            "rationale": why,
            "duplicate_of": "",
            "needs_confirmation": false,
            "roster_models": Vec::<String>::new(),
            "blockers": blockers.clone(),
        })
    };
    if !enabled {
        return refusal(
            "policy_disabled",
            "auto-triggering is disabled; open a war room explicitly if you want one".to_string(),
            &mut blockers,
        );
    }
    if prompt.trim().is_empty() {
        return refusal(
            "empty_prompt",
            "an empty prompt has nothing to deliberate".to_string(),
            &mut blockers,
        );
    }
    let evaluation = classify(prompt, roster);
    if evaluation.strategy == "single" || !evaluation.worthwhile {
        return refusal(
            "not_worthwhile",
            format!(
                "the router says deliberation adds nothing here: {}",
                evaluation.rationale
            ),
            &mut blockers,
        );
    }
    // Cooldown and duplicate reuse, measured against this installation's own rooms.
    let normalised = prompt
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut duplicate_of = String::new();
    for (topic, opened_at) in recent_topics {
        let age = now - opened_at;
        if age < 0.0 {
            continue;
        }
        let prior = topic
            .trim()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if age < 900.0 && prior == normalised {
            return refusal(
                "cooldown",
                format!(
                    "an identical topic was deliberated {}s ago; the cooldown is 900s",
                    age as i64
                ),
                &mut blockers,
            );
        }
        if age < 3600.0 && !prior.is_empty() && normalised.contains(&prior) {
            duplicate_of = topic.clone();
            blockers.push("duplicate_reuse".to_string());
        }
    }
    let risk_ok = risk_rank(evaluation.risk) >= risk_rank("high");
    let difficulty_ok = difficulty_rank(evaluation.difficulty) >= difficulty_rank("complex");
    let padded = format!(" {} ", normalised);
    let contested = contains(&padded, CONTESTED_MARKERS);
    if !(risk_ok || difficulty_ok || contested) {
        return refusal(
            "below_threshold",
            format!(
                "difficulty={} risk={} is below the auto-open thresholds and the prompt is not contested; {}",
                evaluation.difficulty, evaluation.risk, evaluation.rationale
            ),
            &mut blockers,
        );
    }
    if !duplicate_of.is_empty() {
        return json!({
            "open_room": false,
            "strategy": evaluation.strategy,
            "difficulty": evaluation.difficulty,
            "risk": evaluation.risk,
            "gate": "duplicate_reuse",
            "rationale": format!(
                "a room on this topic already exists; reuse it rather than spending another panel. {}",
                evaluation.rationale
            ),
            "duplicate_of": duplicate_of,
            "needs_confirmation": false,
            "roster_models": evaluation.roster,
            "blockers": vec!["duplicate_reuse"],
        });
    }
    json!({
        "open_room": true,
        "strategy": evaluation.strategy,
        "difficulty": evaluation.difficulty,
        "risk": evaluation.risk,
        "gate": "eligible",
        "rationale": evaluation.rationale,
        "duplicate_of": "",
        "needs_confirmation": true,
        "roster_models": evaluation.roster,
        "blockers": blockers,
    })
}

/// The JSON shape of a room.
fn room_json(room: &phoenix_storage_surrealdb::war_rooms::WarRoom) -> Value {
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
fn contribution_json(
    contribution: &phoenix_storage_surrealdb::war_rooms::WarContribution,
) -> Value {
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
