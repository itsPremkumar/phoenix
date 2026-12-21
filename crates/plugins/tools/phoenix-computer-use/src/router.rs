//! The plugin HTTP surface: `/doctor`, `/observe`, `/act`.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::backend::DesktopBackend;
use crate::error::{ComputerError, ToolErrorCode};
use crate::policy::{ComputerAction, Target};

/// State shared by the plugin's routes.
#[derive(Clone)]
pub struct ComputerUseRouterState {
    backend: Arc<dyn DesktopBackend>,
}

impl std::fmt::Debug for ComputerUseRouterState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputerUseRouterState")
            .field("backend", &self.backend)
            .finish()
    }
}

/// Build the plugin router for one backend.
pub fn create_router(backend: Arc<dyn DesktopBackend>) -> Router {
    Router::new()
        .route("/doctor", get(doctor_handler))
        .route("/observe", post(observe_handler))
        .route("/act", post(act_handler))
        .with_state(ComputerUseRouterState { backend })
}

/// The `/observe` body.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObserveBody {
    pub app: String,
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub include_screenshot: bool,
}

async fn doctor_handler(State(state): State<ComputerUseRouterState>) -> Response {
    let backend = Arc::clone(&state.backend);
    match run_blocking(move || backend.doctor()).await {
        Ok(report) => match serde_json::to_value(&report) {
            Ok(report) => {
                (StatusCode::OK, Json(json!({"ok": true, "doctor": report}))).into_response()
            }
            Err(error) => error_response(&ComputerError::Protocol {
                reason: error.to_string(),
            }),
        },
        Err(error) => error_response(&error),
    }
}

async fn observe_handler(
    State(state): State<ComputerUseRouterState>,
    Json(body): Json<ObserveBody>,
) -> Response {
    let target = Target {
        app: body.app,
        window: body.window,
        include_screenshot: body.include_screenshot,
    };
    let backend = Arc::clone(&state.backend);
    match run_blocking(move || backend.observe(&target)).await {
        Ok(observation) => match serde_json::to_value(&observation) {
            Ok(observation) => (
                StatusCode::OK,
                Json(json!({"ok": true, "observation": observation})),
            )
                .into_response(),
            Err(error) => error_response(&ComputerError::Protocol {
                reason: error.to_string(),
            }),
        },
        Err(error) => error_response(&error),
    }
}

async fn act_handler(
    State(state): State<ComputerUseRouterState>,
    Json(body): Json<Value>,
) -> Response {
    let action: ComputerAction = match serde_json::from_value(body) {
        Ok(action) => action,
        Err(error) => {
            return error_response(&ComputerError::InvalidArguments {
                reason: error.to_string(),
            })
        }
    };
    let backend = Arc::clone(&state.backend);
    match run_blocking(move || backend.act(&action)).await {
        Ok(result) => match serde_json::to_value(&result) {
            Ok(result) => {
                (StatusCode::OK, Json(json!({"ok": true, "result": result}))).into_response()
            }
            Err(error) => error_response(&ComputerError::Protocol {
                reason: error.to_string(),
            }),
        },
        Err(error) => error_response(&error),
    }
}

/// Run a synchronous backend call off the async runtime.
async fn run_blocking<T, F>(work: F) -> Result<T, ComputerError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ComputerError> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(join) => Err(ComputerError::Protocol {
            reason: format!("the blocking task failed: {join}"),
        }),
    }
}

fn error_response(error: &ComputerError) -> Response {
    let status = status_for(error);
    (
        status,
        Json(json!({
            "ok": false,
            "error": {"code": error.code(), "message": error.to_string()}
        })),
    )
        .into_response()
}

fn status_for(error: &ComputerError) -> StatusCode {
    match error {
        ComputerError::InvalidArguments { .. } => StatusCode::BAD_REQUEST,
        ComputerError::PolicyDenied { .. }
        | ComputerError::PasswordField { .. }
        | ComputerError::RateLimited { .. } => StatusCode::FORBIDDEN,
        ComputerError::NotConfigured | ComputerError::NotInstalled { .. } => {
            StatusCode::SERVICE_UNAVAILABLE
        }
        ComputerError::Timeout { .. } => StatusCode::GATEWAY_TIMEOUT,
        ComputerError::SessionClosed => StatusCode::CONFLICT,
        ComputerError::Tool { code, .. } => match code {
            ToolErrorCode::InvalidArguments => StatusCode::BAD_REQUEST,
            ToolErrorCode::PolicyDenied
            | ToolErrorCode::PermissionRequired
            | ToolErrorCode::ConfirmRequired
            | ToolErrorCode::ConfirmDenied
            | ToolErrorCode::Paused => StatusCode::FORBIDDEN,
            ToolErrorCode::AppNotFound
            | ToolErrorCode::WindowNotFound
            | ToolErrorCode::ElementNotFound
            | ToolErrorCode::StaleElement => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_GATEWAY,
        },
        _ => StatusCode::BAD_GATEWAY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::fake::FakeBackend;
    use crate::backend::UnavailableBackend;
    use crate::policy::ActionPolicy;
    use crate::session::Limits;
    use axum::body::{to_bytes, Body};
    use axum::http::{header::CONTENT_TYPE, Method, Request};
    use tower::ServiceExt;

    fn fake_router() -> Router {
        let backend = FakeBackend::new(
            ActionPolicy::new(vec!["notepad.exe".into()], 10),
            Limits::default(),
        );
        create_router(Arc::new(backend))
    }

    async fn call(router: Router, method: Method, uri: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let body: Value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    #[tokio::test]
    async fn the_doctor_route_reports_the_backend_state() {
        let (status, body) = call(fake_router(), Method::GET, "/doctor", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], true);
        assert_eq!(body["doctor"]["state"], "available");
    }

    #[tokio::test]
    async fn the_observe_route_denies_a_non_allowlisted_app() {
        let (status, body) = call(
            fake_router(),
            Method::POST,
            "/observe",
            json!({"app": "explorer.exe"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "policy_denied");
    }

    #[tokio::test]
    async fn the_observe_route_returns_the_bounded_observation() {
        let (status, body) = call(
            fake_router(),
            Method::POST,
            "/observe",
            json!({"app": "notepad.exe", "include_screenshot": false}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], true);
        assert_eq!(body["observation"]["app"], "notepad.exe");
        assert!(body["observation"]["tree"]["text"].is_string());
    }

    #[tokio::test]
    async fn the_act_route_refuses_an_unknown_verb() {
        let (status, body) = call(
            fake_router(),
            Method::POST,
            "/act",
            json!({"app": "notepad.exe", "action": "launch_missiles"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_arguments");
    }

    #[tokio::test]
    async fn the_act_route_runs_a_typed_action() {
        let (status, body) = call(
            fake_router(),
            Method::POST,
            "/act",
            json!({"app": "notepad.exe", "action": "focus", "element": 1}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], true);
        assert_eq!(body["result"]["action"], "focus");
    }

    #[tokio::test]
    async fn an_unavailable_backend_is_a_named_state_not_a_pretend_success() {
        let router = create_router(Arc::new(UnavailableBackend::new(
            ComputerError::NotConfigured,
        )));
        let (status, body) = call(
            router.clone(),
            Method::POST,
            "/observe",
            json!({"app": "notepad.exe"}),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"]["code"], "not_configured");
        let (status, body) = call(router, Method::GET, "/doctor", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["doctor"]["state"], "not_configured");
    }
}
