use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_observability::{
    cache_efficiency, classify, CategoryUsage, DailyUsage, ModelUsage, SessionCategory,
    UsageDashboard, UsagePeriod,
};

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/usage/dashboard", get(dashboard))
}

#[derive(Debug, Deserialize)]
pub struct DashboardQuery {
    #[serde(default)]
    pub period: Option<String>,
}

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

    let mut categories: Vec<CategoryUsage> = Vec::new();
    // AL-06: the dashboard structs sum priced rows only; keep a parallel flag
    // per category so an unpriced session is disclosed instead of looking free.
    let mut category_unknown: Vec<bool> = Vec::new();
    for session in &sessions {
        let classification = classify(&session.text);
        let index = match categories
            .iter()
            .position(|entry| entry.category == classification.category)
        {
            Some(index) => index,
            None => {
                categories.push(CategoryUsage {
                    category: classification.category,
                    sessions: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    cost_micros: 0,
                });
                category_unknown.push(false);
                categories.len() - 1
            }
        };
        let entry = &mut categories[index];
        entry.sessions += 1;
        entry.input_tokens += session.input_tokens;
        entry.output_tokens += session.output_tokens;
        entry.cost_micros += session.cost_micros;
        category_unknown[index] |= session.cost_unknown;
    }
    // Sort the category and its AL-06 flag together so the injected JSON
    // cannot attribute an unknown cost to the wrong category.
    let mut category_rows: Vec<(CategoryUsage, bool)> = categories
        .into_iter()
        .zip(category_unknown.into_iter())
        .collect();
    category_rows.sort_by(|left, right| right.0.cost_micros.cmp(&left.0.cost_micros));
    let category_unknown: Vec<bool> = category_rows.iter().map(|(_, unknown)| *unknown).collect();
    let categories: Vec<CategoryUsage> = category_rows
        .into_iter()
        .map(|(category, _)| category)
        .collect();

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
    let cost_unknown = model_rows.iter().any(|row| row.cost_unknown)
        || daily_rows.iter().any(|row| row.cost_unknown)
        || category_unknown.iter().any(|flag| *flag);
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
    let mut structured = serde_json::to_value(&dashboard).unwrap_or_else(|_| json!({}));
    // AL-06: the observability dashboard structs predate nullable cost, so
    // inject the honest flag into the response at every level rather than
    // presenting a partial sum as a measured total.
    if let Some(root) = structured.as_object_mut() {
        root.insert("cost_unknown".into(), json!(cost_unknown));
        if let Some(models) = root.get_mut("models").and_then(Value::as_array_mut) {
            for (value, row) in models.iter_mut().zip(model_rows.iter()) {
                if let Some(object) = value.as_object_mut() {
                    object.insert("cost_unknown".into(), json!(row.cost_unknown));
                }
            }
        }
        if let Some(categories) = root.get_mut("categories").and_then(Value::as_array_mut) {
            for (value, unknown) in categories.iter_mut().zip(category_unknown.iter()) {
                if let Some(object) = value.as_object_mut() {
                    object.insert("cost_unknown".into(), json!(unknown));
                }
            }
        }
        if let Some(daily) = root.get_mut("daily").and_then(Value::as_array_mut) {
            for (value, row) in daily.iter_mut().zip(daily_rows.iter()) {
                if let Some(object) = value.as_object_mut() {
                    object.insert("cost_unknown".into(), json!(row.cost_unknown));
                }
            }
        }
    }
    Json(structured).into_response()
}

pub fn categories() -> Vec<&'static str> {
    SessionCategory::all()
        .iter()
        .map(|category| category.as_str())
        .collect()
}
