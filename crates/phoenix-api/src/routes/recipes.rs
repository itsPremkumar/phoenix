//! The recipe routes: the recipe library, its validation, its plan and its exports.
//!
//! A recipe is a file on the operator's machine, not a row in the database, so these
//! routes are read-mostly: they list, validate, render and plan. Running a recipe needs
//! the agent runtime, which the served API already has — the run route starts a thread and
//! reports the outcome.

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_recipes::{Recipe, RecipePlan};

use crate::AppState;

/// The recipe routes.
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

/// The recipe runs that are not in a terminal state.
///
/// A run left `running` by a process that stopped is not finished: it is resumable, and
/// this is where an operator finds it.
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

/// Resume an interrupted recipe run.
///
/// The run's durable record says which steps finished, so the resume starts at the first
/// step that has not.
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

/// The query for `GET /api/recipes`.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// Include the recipes that do not validate.
    #[serde(default)]
    pub all: bool,
}

/// List the recipes the search path finds.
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

/// Show one recipe.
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

/// Validate one recipe.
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

/// The query for `GET /api/recipes/{name}/plan` and `…/render`.
///
/// The parameters are read from the raw query string rather than through a typed
/// extractor, because a query extractor cannot tell "one value" from "a list" when the key
/// appears once — and `?param=focus=storage` is the natural way to write this.
#[derive(Debug, Default)]
pub struct ParamsQuery {
    /// The `key=value` pairs, in order.
    pub values: Vec<String>,
}

impl ParamsQuery {
    /// Read the parameters out of a raw query string.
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

/// Compile a recipe into its plan.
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
    // The plan carries the recipe's directory, so a sub-recipe's path resolves against
    // the recipe's own directory.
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

/// Render a recipe with its parameters resolved.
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

/// The body of `POST /api/recipes/{name}/run`.
#[derive(Debug, Default, Deserialize)]
pub struct RunRecipe {
    /// The parameters, as `key=value` pairs.
    #[serde(default)]
    pub param: Vec<String>,
    /// The thread to run in. A new thread is created when this is omitted.
    #[serde(default)]
    pub thread_id: Option<String>,
}

/// Run a recipe: every step runs as a real agent turn.
///
/// The run uses the API's own agent runtime, so it goes through the same tool registry,
/// approvals and sandbox as a turn started from the browser. A step that does not meet its
/// criteria is reported as a failure, and the response says so.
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

/// Find or create the thread the recipe runs in.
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

/// Parse `key=value` parameter arguments.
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

/// Report an error in the shape the API uses.
fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// The recipe this route serves, for a caller that already has one.
pub fn recipe_json(recipe: &Recipe) -> Value {
    serde_json::to_value(recipe).unwrap_or(Value::Null)
}

/// The body of `POST /api/recipes` — a recipe a client wants to store.
#[derive(Debug, Deserialize)]
pub struct SaveRecipe {
    pub name: String,
    pub recipe: Value,
}

/// The result of a save.
#[derive(Debug, serde::Serialize)]
pub struct SaveRecipeResult {
    pub name: String,
    pub path: String,
}
/// Save a recipe into the workspace's recipe directory.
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
