use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{scan_text, EgressPolicy, Redactor};

/// Route state for the security API: the egress policy every SSRF check
/// applies. The plugin host builds it from the operator's configuration.
#[derive(Clone, Default, Debug)]
pub struct SecurityApiState {
    egress: EgressPolicy,
}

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

/// Builds the security API with the default egress policy.
pub fn create_router() -> Router {
    create_router_with_egress(EgressPolicy::default())
}

/// Builds the security API with an explicit egress policy, so configured
/// allow/deny/private-network settings reach the SSRF check.
pub fn create_router_with_egress(egress: EgressPolicy) -> Router {
    let state = Arc::new(SecurityApiState { egress });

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

async fn scan_handler(Json(payload): Json<ScanTextRequest>) -> impl IntoResponse {
    let findings = scan_text(&payload.text, "input");
    Json(json!({
        "has_secrets": !findings.is_empty(),
        "findings_count": findings.len(),
        "findings": findings
    }))
}

async fn redact_handler(Json(payload): Json<RedactRequest>) -> impl IntoResponse {
    let redactor = Redactor::new();
    let redacted = redactor.redact(&payload.text);
    Json(json!({
        "original_len": payload.text.len(),
        "redacted": redacted
    }))
}

async fn ssrf_check_handler(
    State(state): State<Arc<SecurityApiState>>,
    Json(payload): Json<SsrfCheckRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let policy = &state.egress;
    let Ok(parsed) = url::Url::parse(&payload.url) else {
        return Ok(Json(json!({
            "allowed": false,
            "url": payload.url,
            "reason": "invalid URL syntax"
        })));
    };

    match policy.check_url(&parsed) {
        Ok(()) => Ok(Json(json!({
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

#[cfg(test)]
mod tests {
    use super::*;

    async fn check(policy: EgressPolicy, url: &str) -> Value {
        let response = ssrf_check_handler(
            State(Arc::new(SecurityApiState { egress: policy })),
            Json(SsrfCheckRequest {
                url: url.to_owned(),
            }),
        )
        .await
        .expect("the SSRF check answers with a JSON verdict");
        response.0
    }

    #[tokio::test]
    async fn a_configured_deny_list_refuses_the_host() {
        let policy = EgressPolicy {
            denied_hosts: vec!["blocked.example".into()],
            ..Default::default()
        };
        let verdict = check(policy, "https://blocked.example/v1").await;
        assert_eq!(verdict["allowed"], json!(false));
        assert!(verdict["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("explicitly denied")));
    }

    #[tokio::test]
    async fn an_allow_list_restricts_hosts_it_does_not_name() {
        let policy = EgressPolicy {
            allowed_hosts: Some(vec!["allowed.example".into()]),
            ..Default::default()
        };
        assert_eq!(
            check(policy.clone(), "https://allowed.example/v1").await["allowed"],
            json!(true)
        );
        assert_eq!(
            check(policy, "https://other.example/v1").await["allowed"],
            json!(false)
        );
    }

    #[tokio::test]
    async fn the_default_policy_keeps_the_current_behavior() {
        assert_eq!(
            check(EgressPolicy::default(), "https://example.com/v1").await["allowed"],
            json!(true)
        );
        assert_eq!(
            check(EgressPolicy::default(), "http://127.0.0.1:8080/").await["allowed"],
            json!(false)
        );
    }
}
