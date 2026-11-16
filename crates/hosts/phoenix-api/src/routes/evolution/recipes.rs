use axum::extract::{Path, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_recipes::Recipe;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/recipes", get(list).post(save_recipe))
        .route("/api/recipes/runs", get(list_runs))
        .route("/api/recipes/runs/{run_id}/resume", post(resume))
        .route("/api/recipes/{name}", get(show))
        .route("/api/recipes/{name}/validate", get(validate))
        .route("/api/recipes/{name}/plan", get(plan))
        .route("/api/recipes/{name}/render", get(render))
        .route("/api/recipes/{name}/run", post(run))
}

async fn list_runs(State(state): State<AppState>) -> Response {
    match state.store.list_resumable_recipe_runs(200).await {
        Ok(runs) => Json(json!({
            "data": runs
                .iter()
                .map(|run| json!({
                    "id": run.id,
                    "recipe": run.recipe_name,
                    "thread_id": run.thread_id,
                    "state": run.state,
                    "steps": run.step_states().len(),
                    "created_at": run.created_at,
                    "updated_at": run.updated_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn resume(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let runner = phoenix_agent::RecipeRunner::new(state.agent.clone());
    match runner.resume(&run_id).await {
        Ok(outcome) => {
            let status = if outcome.succeeded {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            };
            (
                status,
                Json(json!({
                    "run_id": run_id,
                    "thread_id": outcome.thread_id.to_string(),
                    "succeeded": outcome.succeeded,
                    "output": outcome.output,
                    "error": outcome.error,
                    "steps": outcome
                        .steps
                        .iter()
                        .map(|step| json!({
                            "id": step.id,
                            "attempts": step.attempts,
                            "succeeded": step.succeeded,
                            "error": step.error,
                        }))
                        .collect::<Vec<_>>(),
                })),
            )
                .into_response()
        }
        Err(error) => api_error(StatusCode::NOT_FOUND, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub all: bool,
}

async fn list(State(_state): State<AppState>, Query(query): Query<ListQuery>) -> Response {
    let recipes = phoenix_recipes::list_recipes();
    let data: Vec<Value> = recipes
        .into_iter()
        .filter(|recipe| query.all || recipe.valid)
        .map(|recipe| {
            json!({
                "id": recipe.id,
                "name": recipe.name,
                "title": recipe.title,
                "description": recipe.description,
                "parameters": recipe.parameters,
                "path": recipe.path,
                "valid": recipe.valid,
                "error": recipe.error,
            })
        })
        .collect();
    Json(json!({ "data": data })).into_response()
}

async fn show(State(_state): State<AppState>, Path(name): Path<String>) -> Response {
    match phoenix_recipes::load_recipe_verbatim(&name) {
        Ok((recipe, file)) => {
            let report = phoenix_recipes::validate_recipe(&recipe);
            Json(json!({
                "name": name,
                "path": file.file_path,
                "recipe": recipe,
                "valid": report.is_valid(),
                "errors": report.errors,
                "warnings": report.warnings,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::NOT_FOUND, &error.to_string()),
    }
}

async fn validate(State(_state): State<AppState>, Path(name): Path<String>) -> Response {
    match phoenix_recipes::load_recipe_verbatim(&name) {
        Ok((recipe, _file)) => {
            let report = phoenix_recipes::validate_recipe(&recipe);
            Json(json!({
                "name": name,
                "valid": report.is_valid(),
                "errors": report.errors,
                "warnings": report.warnings,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::NOT_FOUND, &error.to_string()),
    }
}

#[derive(Debug, Default)]
pub struct ParamsQuery {
    pub values: Vec<String>,
}

impl ParamsQuery {
    pub fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw else {
            return Self::default();
        };
        let values = url::form_urlencoded::parse(raw.as_bytes())
            .filter(|(key, _)| key == "param")
            .map(|(_, value)| value.to_string())
            .filter(|value| !value.is_empty())
            .collect();
        Self { values }
    }
}

async fn plan(
    State(_state): State<AppState>,
    Path(name): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let query = ParamsQuery::parse(raw.as_deref());
    let values = match parse_params(&query.values) {
        Ok(values) => values,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let plan = match phoenix_recipes::loader::load_recipe_plan(&name, &values) {
        Ok(plan) => plan,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    {
        Json(json!({
            "name": name,
            "summary": plan.summary,
            "steps": plan.steps.len(),
            "layers": plan.layer_summary(),
            "plan": plan.to_plan_json(),
            "graph": plan.to_graph_json(),
        }))
        .into_response()
    }
}

async fn render(
    State(_state): State<AppState>,
    Path(name): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let query = ParamsQuery::parse(raw.as_deref());
    let values = match parse_params(&query.values) {
        Ok(values) => values,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    match phoenix_recipes::load_recipe(&name, &values, None) {
        Ok(recipe) => Json(json!({
            "name": name,
            "recipe": recipe,
            "yaml": recipe.to_yaml().unwrap_or_default(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct RunRecipe {
    #[serde(default)]
    pub param: Vec<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
}

async fn run(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<RunRecipe>,
) -> Response {
    let values = match parse_params(&body.param) {
        Ok(values) => values,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let plan = match phoenix_recipes::loader::load_recipe_plan(&name, &values) {
        Ok(plan) => plan,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    let thread_id = match resolve_thread(&state, body.thread_id.as_deref()).await {
        Ok(thread_id) => thread_id,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    let runner = phoenix_agent::RecipeRunner::new(state.agent.clone());
    match runner.run_durable(thread_id, &plan, &name).await {
        Ok(outcome) => {
            let status = if outcome.succeeded {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            };
            (
                status,
                Json(json!({
                    "name": name,
                    "thread_id": thread_id.to_string(),
                    "succeeded": outcome.succeeded,
                    "output": outcome.output,
                    "error": outcome.error,
                    "steps": outcome
                        .steps
                        .iter()
                        .map(|step| json!({
                            "id": step.id,
                            "attempts": step.attempts,
                            "succeeded": step.succeeded,
                            "error": step.error,
                        }))
                        .collect::<Vec<_>>(),
                })),
            )
                .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn resolve_thread(
    state: &AppState,
    requested: Option<&str>,
) -> Result<phoenix_core::ThreadId, String> {
    if let Some(requested) = requested {
        let thread_id: phoenix_core::ThreadId = requested
            .parse()
            .map_err(|_| format!("`{requested}` is not a thread id"))?;
        return Ok(thread_id);
    }
    let thread_id = phoenix_core::ThreadId::new();
    state
        .store
        .create_thread(thread_id, Some("recipe run"), None)
        .await
        .map_err(|error| error.to_string())?;
    Ok(thread_id)
}

fn parse_params(params: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut values = Vec::new();
    for param in params {
        let Some((key, value)) = param.split_once('=') else {
            return Err(format!("`{param}` is not a `key=value` pair"));
        };
        if key.trim().is_empty() {
            return Err(format!("`{param}` has an empty key"));
        }
        values.push((key.trim().to_string(), value.to_string()));
    }
    Ok(values)
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

pub fn recipe_json(recipe: &Recipe) -> Value {
    serde_json::to_value(recipe).unwrap_or(Value::Null)
}

#[derive(Debug, Deserialize)]
pub struct SaveRecipe {
    pub name: String,
    pub recipe: Value,
}

#[derive(Debug, serde::Serialize)]
pub struct SaveRecipeResult {
    pub name: String,
    pub path: String,
}
async fn save_recipe(State(_state): State<AppState>, Json(body): Json<SaveRecipe>) -> Response {
    let recipe: Recipe = match serde_json::from_value(body.recipe) {
        Ok(recipe) => recipe,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    let report = phoenix_recipes::validate_recipe(&recipe);
    if !report.is_valid() {
        return api_error(StatusCode::BAD_REQUEST, &report.error_text());
    }
    let directory = std::path::PathBuf::from(".phoenix").join("recipes");
    match phoenix_recipes::save_recipe(&recipe, &directory) {
        Ok(path) => Json(SaveRecipeResult {
            name: body.name,
            path: path.display().to_string(),
        })
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}
