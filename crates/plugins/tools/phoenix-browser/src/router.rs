use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct NavigateRequest {
    pub url: String,
}

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/status", get(status_handler))
        .route("/backends", get(backends_handler))
        .route("/navigate", post(navigate_handler))
        .route("/screenshot", post(screenshot_handler))
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.browser.core",
        "tier": "multimodal_browser"
    }))
}

async fn status_handler() -> impl IntoResponse {
    Json(json!({
        "status": "unavailable",
        "message": "The standalone browser API is not connected to a browser session.",
        "use": "/api/threads/{thread_id}/browser/*"
    }))
}

/// The backend capability report. This route carries no operator settings, so
/// it reports the typed defaults and says so instead of pretending otherwise.
async fn backends_handler() -> (StatusCode, Json<serde_json::Value>) {
    let config = crate::BrowserConfig::default();
    match crate::engine::capability_report_json(&config) {
        Ok(report) => (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "settings_source": "defaults",
                "report": report,
            })),
        ),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"status": "error", "message": error.to_string()})),
        ),
    }
}

async fn navigate_handler(
    Json(_payload): Json<NavigateRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    unavailable("navigation")
}

async fn screenshot_handler() -> (StatusCode, Json<serde_json::Value>) {
    unavailable("screenshots")
}

fn unavailable(capability: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "status": "unavailable",
            "capability": capability,
            "message": "No browser session is attached to this endpoint. Use the authenticated, thread-scoped browser API.",
            "use": "/api/threads/{thread_id}/browser/*"
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn standalone_navigation_never_claims_success_without_a_session() {
        let (status, Json(body)) = navigate_handler(Json(NavigateRequest {
            url: "https://example.com".into(),
        }))
        .await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "unavailable");
        assert_eq!(body["capability"], "navigation");
    }

    #[tokio::test]
    async fn standalone_screenshot_never_claims_capture_without_a_session() {
        let (status, Json(body)) = screenshot_handler().await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "unavailable");
        assert_eq!(body["capability"], "screenshots");
    }

    #[tokio::test]
    async fn the_backends_route_reports_defaults_without_claiming_a_backend() {
        let (status, Json(body)) = backends_handler().await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["settings_source"], "defaults");
        assert_eq!(body["report"]["default_backend"], "chrome_cdp");
        let backends = body["report"]["backends"].as_array().expect("backend rows");
        assert_eq!(backends.len(), 3);
        for entry in backends {
            let state = entry["state"].as_str().expect("state");
            assert!(
                ["available", "not_installed", "not_configured"].contains(&state),
                "unexpected state {state}"
            );
        }
    }
}
