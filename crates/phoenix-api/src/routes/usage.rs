//! The usage dashboard route.
//!
//! The dashboard answers the question a token bill raises: *what was the money spent
//! on?* The answer is the usage per model, per day, and per kind of work.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_observability::{
    cache_efficiency, classify, CategoryUsage, DailyUsage, ModelUsage, SessionCategory,
    UsageDashboard, UsagePeriod,
};

use crate::AppState;

/// The usage routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/usage/dashboard", get(dashboard))
}

/// The query of `GET /api/usage/dashboard`.
#[derive(Debug, Deserialize)]
pub struct DashboardQuery {
    /// `today`, `week`, `month` or `all`.
    #[serde(default)]
    pub period: Option<String>,
}

/// The dashboard.
async fn dashboard(State(state): State<AppState>, Query(query): Query<DashboardQuery>) -> Response {
    let period = query
        .period
        .as_deref()
        .and_then(UsagePeriod::parse)
        .unwrap_or(UsagePeriod::Week);
    let now = chrono::Utc::now();
    let since = period.start(now);

    let model_rows = match state.store.usage_by_model(since).await {
        Ok(rows) => rows,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let daily_rows = match state.store.usage_by_day(since).await {
        Ok(rows) => rows,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let sessions = match state.store.session_usage(since, 500).await {
        Ok(rows) => rows,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };

    let models: Vec<ModelUsage> = model_rows
        .iter()
        .map(|row| ModelUsage {
            model: row.model.clone(),
            provider: row.provider.clone(),
            requests: row.requests,
            input_tokens: row.input_tokens,
            output_tokens: row.output_tokens,
            cached_input_tokens: row.cached_input_tokens,
            cost_micros: row.cost_micros,
            cache_efficiency: cache_efficiency(row.input_tokens, row.cached_input_tokens),
            average_latency_ms: if row.requests > 0 {
                row.total_latency_ms / row.requests
            } else {
                0
            },
        })
        .collect();

    // The categories: each session is classified, and the tokens are rolled up.
    let mut categories: Vec<CategoryUsage> = Vec::new();
    for session in &sessions {
        let classification = classify(&session.text);
        let entry = match categories
            .iter_mut()
            .find(|entry| entry.category == classification.category)
        {
            Some(entry) => entry,
            None => {
                categories.push(CategoryUsage {
                    category: classification.category,
                    sessions: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    cost_micros: 0,
                });
                categories.last_mut().expect("just pushed")
            }
        };
        entry.sessions += 1;
        entry.input_tokens += session.input_tokens;
        entry.output_tokens += session.output_tokens;
        entry.cost_micros += session.cost_micros;
    }
    categories.sort_by(|left, right| right.cost_micros.cmp(&left.cost_micros));

    let daily: Vec<DailyUsage> = daily_rows
        .iter()
        .map(|row| DailyUsage {
            day: row.day.clone(),
            requests: row.requests,
            input_tokens: row.input_tokens,
            output_tokens: row.output_tokens,
            cost_micros: row.cost_micros,
        })
        .collect();

    let input_tokens: i64 = model_rows.iter().map(|row| row.input_tokens).sum();
    let output_tokens: i64 = model_rows.iter().map(|row| row.output_tokens).sum();
    let cached_input_tokens: i64 = model_rows.iter().map(|row| row.cached_input_tokens).sum();
    let cost_micros: i64 = model_rows.iter().map(|row| row.cost_micros).sum();
    let requests: i64 = model_rows.iter().map(|row| row.requests).sum();

    let dashboard = UsageDashboard {
        period: period.as_str().to_string(),
        requests,
        input_tokens,
        output_tokens,
        cached_input_tokens,
        cost_micros,
        cache_efficiency: cache_efficiency(input_tokens, cached_input_tokens),
        models,
        categories,
        daily,
    };
    let structured = serde_json::to_value(&dashboard).unwrap_or_else(|_| json!({}));
    Json(structured).into_response()
}

/// The categories the dashboard reports, for the UI.
pub fn categories() -> Vec<&'static str> {
    SessionCategory::all()
        .iter()
        .map(|category| category.as_str())
        .collect()
}
