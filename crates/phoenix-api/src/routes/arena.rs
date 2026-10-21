//! The arena routes.
//!
//! The arena runs one task through several strategies and keeps the best answer. The
//! comparison is blind — the judge does not see which strategy produced an answer — and a
//! tie is broken by a fixed rule, so the result never depends on the order the answers
//! arrived in.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_orchestrator::arena::{ArenaRules, Card, Judgements};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The arena routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/arena/tournament", post(run_tournament))
}

/// The body of a tournament.
#[derive(Debug, Deserialize)]
pub struct TournamentRequest {
    /// The task every strategy answered.
    pub task: String,
    /// The strategies' answers.
    pub cards: Vec<CardRequest>,
    /// The judge's score for each strategy.
    #[serde(default)]
    pub judgements: std::collections::BTreeMap<String, f64>,
    /// The rules, when the caller narrows them.
    #[serde(default)]
    pub rules: Option<ArenaRulesRequest>,
}

/// One strategy's answer.
#[derive(Debug, Deserialize)]
pub struct CardRequest {
    /// The strategy that produced the answer.
    pub strategy: String,
    /// The answer.
    pub answer: String,
}

/// The rules of a tournament.
#[derive(Debug, Deserialize)]
pub struct ArenaRulesRequest {
    /// The maximum number of rounds.
    pub max_rounds: Option<usize>,
    /// The maximum number of strategies.
    pub max_strategies: Option<usize>,
    /// The maximum number of characters of answer a judge sees.
    pub max_answer_chars: Option<usize>,
}

/// Run a tournament.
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
        Err(reason) => crate::api_error(StatusCode::BAD_REQUEST, &reason),
    }
}
