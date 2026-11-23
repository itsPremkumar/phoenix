use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_orchestrator::arena::{ArenaRules, Card, Judgements};
use serde::Deserialize;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/arena/tournament", post(run_tournament))
}

#[derive(Debug, Deserialize)]
pub struct TournamentRequest {
    pub task: String,
    pub cards: Vec<CardRequest>,
    #[serde(default)]
    pub judgements: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub rules: Option<ArenaRulesRequest>,
}

#[derive(Debug, Deserialize)]
pub struct CardRequest {
    pub strategy: String,
    pub answer: String,
}

#[derive(Debug, Deserialize)]
pub struct ArenaRulesRequest {
    pub max_rounds: Option<usize>,
    pub max_strategies: Option<usize>,
    pub max_answer_chars: Option<usize>,
}

async fn run_tournament(
    State(_state): State<AppState>,
    Json(body): Json<TournamentRequest>,
) -> Response {
    let cards: Vec<Card> = body
        .cards
        .into_iter()
        .map(|card| Card {
            strategy: card.strategy,
            answer: card.answer,
            score: 0.0,
            judged: false,
        })
        .collect();
    let judgements: Judgements = body
        .judgements
        .into_iter()
        .map(|(strategy, score)| (strategy, score.clamp(0.0, 1.0)))
        .collect();
    let defaults = ArenaRules::default();
    let rules = ArenaRules {
        max_rounds: body
            .rules
            .as_ref()
            .and_then(|rules| rules.max_rounds)
            .unwrap_or(defaults.max_rounds)
            .clamp(1, 32),
        max_strategies: body
            .rules
            .as_ref()
            .and_then(|rules| rules.max_strategies)
            .unwrap_or(defaults.max_strategies)
            .clamp(2, 64),
        max_answer_chars: body
            .rules
            .as_ref()
            .and_then(|rules| rules.max_answer_chars)
            .unwrap_or(defaults.max_answer_chars)
            .clamp(256, 64 * 1024),
    };
    match phoenix_orchestrator::arena::run(&body.task, &cards, &judgements, &rules) {
        Ok(tournament) => {
            let value = tournament.to_json();
            Json(value).into_response()
        }
        Err(reason) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &reason),
    }
}
