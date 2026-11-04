//! Security Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Security services:
//! `/api/plugins/phoenix.security.core/v1/*`

use std::sync::Arc;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{scan_text, EgressPolicy, Redactor};

#[derive(Clone, Default)]
pub struct SecurityApiState;

#[derive(Debug, Deserialize)]
pub struct ScanTextRequest {
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct RedactRequest {
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct SsrfCheckRequest {
    pub url: String,
}

pub fn create_router() -> Router {
    let state = Arc::new(SecurityApiState);

    Router::new()
        .route("/health", get(health_check))
        .route("/scan", post(scan_handler))
        .route("/redact", post(redact_handler))
        .route("/ssrf/check", post(ssrf_check_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.security.core",
        "tier": "policy_barrier"
    }))
}

async fn scan_handler(
    Json(payload): Json<ScanTextRequest>,
) -> impl IntoResponse {
    let findings = scan_text(&payload.text, "input");
    Json(json!({
        "has_secrets": !findings.is_empty(),
        "findings_count": findings.len(),
        "findings": findings
    }))
}

async fn redact_handler(
    Json(payload): Json<RedactRequest>,
) -> impl IntoResponse {
    let redactor = Redactor::new();
    let redacted = redactor.redact(&payload.text);
    Json(json!({
        "original_len": payload.text.len(),
        "redacted": redacted
    }))
}

async fn ssrf_check_handler(
    Json(payload): Json<SsrfCheckRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let policy = EgressPolicy::default();
    let Ok(parsed) = url::Url::parse(&payload.url) else {
        return Ok(Json(json!({
            "allowed": false,
            "url": payload.url,
            "reason": "invalid URL syntax"
        })));
    };

    match policy.check_url(&parsed) {
        Ok(_) => Ok(Json(json!({
            "allowed": true,
            "url": payload.url
        }))),
        Err(err) => Ok(Json(json!({
            "allowed": false,
            "url": payload.url,
            "reason": err.to_string()
        }))),
    }
}
