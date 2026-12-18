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

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/war-rooms", get(list_rooms).post(create_room))
        .route("/api/war-rooms/analytics", get(analytics))
        .route("/api/war-rooms/trigger-policy", get(trigger_policy))
        .route("/api/war-rooms/evaluate", post(evaluate_room))
        .route(
            "/api/war-rooms/{room_id}",
            get(read_room).delete(delete_room),
        )
        .route("/api/war-rooms/{room_id}/contributions", post(contribute))
        .route("/api/war-rooms/{room_id}/close", post(close_room))
        .route("/api/war-rooms/{room_id}/transcript", get(transcript))
}

#[derive(Debug, Deserialize)]
pub struct CreateRoomRequest {
    pub question: String,
    #[serde(default)]
    pub policy: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ContributionRequest {
    pub author: String,
    pub stance: String,
    pub body: String,
}

#[derive(Debug, Deserialize)]
pub struct RoomQuery {
    state: Option<String>,
    limit: Option<usize>,
}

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

/// Close a room that is still open.
///
/// `close_war_room` already returns an already-closed room unchanged, so the
/// handler reads first: a second close is answered as a 409 conflict instead
/// of a misleading 200 that suggests it did something.
async fn close_room(State(state): State<AppState>, Path(room_id): Path<String>) -> Response {
    let repository = war_rooms(&state);
    let room = match repository.get_war_room(&room_id).await {
        Ok(Some(room)) => room,
        Ok(None) => return crate::api_error(StatusCode::NOT_FOUND, "war room not found"),
        Err(error) => return repository_error(error),
    };
    if room.state != "open" {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!("war room is already {}", room.state),
        );
    }
    match repository.close_war_room(&room_id).await {
        Ok(room) => Json(json!({"data": room_json(&room)})).into_response(),
        Err(error) => repository_error(error),
    }
}

async fn delete_room(State(state): State<AppState>, Path(room_id): Path<String>) -> Response {
    match war_rooms(&state).delete_war_room(&room_id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "war room not found"),
        Err(error) => repository_error(error),
    }
}

/// Map a storage error to the status its type already carries.
///
/// The read routes above predate this and answer every repository failure as
/// a 500 or 400; new lifecycle writes keep the distinction so a missing room,
/// a refused write and a broken store stay different answers.
fn repository_error(error: phoenix_core::PhoenixError) -> Response {
    match &error {
        phoenix_core::PhoenixError::NotFound { .. } => {
            crate::api_error(StatusCode::NOT_FOUND, &error.public_message())
        }
        phoenix_core::PhoenixError::Invalid(_) => {
            crate::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
        phoenix_core::PhoenixError::Conflict(_) => {
            crate::api_error(StatusCode::CONFLICT, &error.public_message())
        }
        _ => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
pub struct RoomScopeQuery {
    room: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct EvaluateRoomRequest {
    pub topic: String,
    #[serde(default = "default_simulate")]
    pub simulate_enabled: bool,
}

fn default_simulate() -> bool {
    true
}

#[derive(Default)]
struct RoomTally {
    supports: i64,
    opposes: i64,
    unsure: i64,
}

impl RoomTally {
    fn record(&mut self, stance: &str, total: i64) {
        match stance {
            "supports" => self.supports += total,
            "opposes" => self.opposes += total,
            "unsure" => self.unsure += total,
            // Contribution stances are validated on write; anything else is
            // legacy data the old per-row tally also ignored.
            _ => {}
        }
    }
}

/// Fold per-stance aggregate rows into one tally per room.
fn tallies_by_room(
    counts: impl IntoIterator<Item = phoenix_storage_surrealdb::war_rooms::WarStanceCount>,
) -> std::collections::HashMap<String, RoomTally> {
    let mut tallies: std::collections::HashMap<String, RoomTally> =
        std::collections::HashMap::new();
    for count in counts {
        tallies
            .entry(count.room_id)
            .or_default()
            .record(&count.stance, count.total);
    }
    tallies
}

/// One room's measured contribution to the analytics payload.
struct RoomMeasurement {
    state: String,
    policy: String,
    tally: RoomTally,
    duration_seconds: Option<f64>,
}

/// Build the analytics answer from what was actually read.
///
/// Nothing here is a placeholder: a field this build cannot measure is `null`
/// and named in `notes`, never a zero that reads as a measurement. A war room
/// records no strategy of its own - the client renders its quorum policy as
/// the room's strategy - so `by_strategy` is the measured policy distribution
/// rather than an empty map. A war room also has no room-scope field, so the
/// numbers always cover every room and no `?room=` value is echoed as if it
/// had narrowed them.
fn analytics_payload(rooms: &[RoomMeasurement]) -> Value {
    let mut by_status: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut by_policy: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut durations: Vec<f64> = Vec::new();
    let mut dissent_stages = 0i64;
    let mut agreeing_members = 0i64;
    let mut undecided_members = 0i64;
    for room in rooms {
        *by_status.entry(room.state.clone()).or_insert(0) += 1;
        *by_policy.entry(room.policy.clone()).or_insert(0) += 1;
        agreeing_members += room.tally.supports;
        undecided_members += room.tally.unsure;
        if room.tally.opposes > 0 {
            dissent_stages += 1;
        }
        if let Some(duration) = room.duration_seconds {
            durations.push(duration);
        }
    }
    durations.sort_by(f64::total_cmp);
    let percentile = |fraction: f64| -> f64 {
        if durations.is_empty() {
            return 0.0;
        }
        let index = (fraction * (durations.len() - 1) as f64).round() as usize;
        let value = durations[index.min(durations.len() - 1)];
        (value * 1000.0).round() / 1000.0
    };
    let by_strategy = by_policy.clone();
    json!({
        "ok": true,
        "runs": rooms.len(),
        // No partial read exists: a room whose contributions cannot be read
        // fails the whole request, so there is no unreadable count to report.
        "unreadable": Value::Null,
        "by_status": by_status,
        "by_policy": by_policy,
        "by_strategy": by_strategy,
        // Taint and collusion screening are not recorded by Phoenix war
        // rooms; a zero would claim the screen ran and found nothing.
        "tainted_runs": Value::Null,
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
            "taint and collusion screening are not recorded by Phoenix war rooms, so tainted_runs is null rather than zero-valued",
            "unreadable is null: a war-room read either succeeds or fails the whole request, so there is no partial count to report",
            "war rooms record no per-room strategy; by_strategy counts the quorum policy the room ran under, the value the client shows as its strategy",
            "durations are measured from a room's creation to its close",
            "a war room has no room-scope field, so these numbers cover every room; a ?room= parameter is not applied and is not echoed back",
        ],
    })
}

async fn analytics(State(state): State<AppState>) -> Response {
    let repository = war_rooms(&state);
    let rooms = match repository.list_war_rooms(None, 500).await {
        Ok(rooms) => rooms,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
        }
    };
    // One aggregate for every listed room instead of a 10k-row read per room.
    let room_ids: Vec<String> = rooms.iter().map(|room| room.id.clone()).collect();
    let stance_counts = match repository.count_war_stances(&room_ids).await {
        Ok(counts) => counts,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
        }
    };
    let mut tallies = tallies_by_room(stance_counts);
    let mut measurements = Vec::with_capacity(rooms.len());
    for room in &rooms {
        let duration_seconds = room
            .closed_at
            .as_deref()
            .and_then(|closed_at| {
                let started = chrono::DateTime::parse_from_rfc3339(&room.created_at).ok()?;
                let finished = chrono::DateTime::parse_from_rfc3339(closed_at).ok()?;
                Some((finished - started).num_milliseconds() as f64 / 1000.0)
            });
        measurements.push(RoomMeasurement {
            state: room.state.clone(),
            policy: room.policy.clone(),
            tally: tallies.remove(&room.id).unwrap_or_default(),
            duration_seconds,
        });
    }
    Json(analytics_payload(&measurements)).into_response()
}

async fn trigger_policy() -> Response {
    Json(json!({
        "ok": true,
        "policy": trigger_policy_json(false),
        "note": "Phoenix never opens a war room automatically; this reports the thresholds a simulated evaluation uses.",
    }))
    .into_response()
}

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

struct RouterEvaluation {
    difficulty: &'static str,
    risk: &'static str,
    strategy: &'static str,
    roster: Vec<String>,
    rationale: String,
    worthwhile: bool,
}

const DEBATE_PATTERNS: &[&str] = &[
    " vs ",
    " versus ",
    "pros and cons",
    "trade-off",
    "tradeoff",
    "debate",
    "compare",
];

const COUNCIL_PATTERNS: &[&str] = &[
    "architecture",
    "council",
    "consensus",
    "security audit",
    "design review",
    "refactor system",
    "strategy",
];

const CRITICAL_PATTERNS: &[&str] = &[
    "drop table",
    "rm -rf",
    "production deploy",
    "delete database",
    "security breach",
];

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

fn contains(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn risk_rank(risk: &str) -> usize {
    match risk {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        _ => 3,
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(state: &str, policy: &str, supports: i64, opposes: i64) -> RoomMeasurement {
        RoomMeasurement {
            state: state.to_string(),
            policy: policy.to_string(),
            tally: RoomTally {
                supports,
                opposes,
                unsure: 0,
            },
            duration_seconds: None,
        }
    }

    #[test]
    fn an_unmeasured_field_is_null_not_a_zero() {
        let payload = analytics_payload(&[]);
        // The note says screening is not recorded; the payload must agree.
        assert_eq!(payload["tainted_runs"], Value::Null);
        assert_eq!(payload["unreadable"], Value::Null);
        assert_eq!(payload["runs"], json!(0));
        assert_eq!(payload["by_strategy"], json!({}));
        assert_eq!(payload["duration_seconds"]["count"], json!(0));
        // There is no room scope to echo: the numbers always cover every room.
        assert!(payload.get("room").is_none());
    }

    #[test]
    fn every_distribution_is_derived_from_the_rooms() {
        let rooms = vec![
            measured("open", "majority", 2, 0),
            measured("open", "majority", 1, 1),
            measured("closed", "any", 3, 0),
        ];
        let payload = analytics_payload(&rooms);
        assert_eq!(payload["runs"], json!(3));
        assert_eq!(payload["by_status"], json!({"open": 2, "closed": 1}));
        assert_eq!(payload["by_policy"], json!({"majority": 2, "any": 1}));
        // A room's recorded strategy is its quorum policy, so the two
        // distributions are the same measurement, not an empty placeholder.
        assert_eq!(payload["by_strategy"], payload["by_policy"]);
        assert_eq!(payload["stages_with_dissent"], json!(1));
        assert_eq!(payload["total_agreeing_members"], json!(6));
    }

    #[test]
    fn durations_come_only_from_closed_rooms() {
        let mut first = measured("closed", "any", 1, 0);
        first.duration_seconds = Some(10.0);
        let mut second = measured("closed", "any", 1, 0);
        second.duration_seconds = Some(20.0);
        let mut third = measured("closed", "any", 1, 0);
        third.duration_seconds = Some(30.0);
        let open = measured("open", "any", 1, 0);
        let payload = analytics_payload(&[first, second, third, open]);
        assert_eq!(payload["duration_seconds"]["count"], json!(3));
        assert_eq!(payload["duration_seconds"]["p50"], json!(20.0));
        assert_eq!(payload["duration_seconds"]["max"], json!(30.0));
    }

    #[test]
    fn stance_aggregates_fold_into_the_same_tally_as_row_filtering() {
        use phoenix_storage_surrealdb::war_rooms::WarStanceCount;
        let counts = vec![
            WarStanceCount {
                room_id: "a".into(),
                stance: "supports".into(),
                total: 2,
            },
            WarStanceCount {
                room_id: "a".into(),
                stance: "opposes".into(),
                total: 1,
            },
            WarStanceCount {
                room_id: "b".into(),
                stance: "unsure".into(),
                total: 3,
            },
            WarStanceCount {
                room_id: "b".into(),
                stance: "supports".into(),
                total: 1,
            },
            WarStanceCount {
                room_id: "b".into(),
                stance: "legacy".into(),
                total: 9,
            },
        ];
        let mut tallies = tallies_by_room(counts);
        let a = tallies.remove("a").expect("room a");
        assert_eq!((a.supports, a.opposes, a.unsure), (2, 1, 0));
        let b = tallies.remove("b").expect("room b");
        assert_eq!((b.supports, b.opposes, b.unsure), (1, 0, 3));
        assert!(tallies.is_empty());
    }
}
