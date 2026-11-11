//! Integrations: the Lark (Feishu) installation lifecycle.
//!
//! Alpha exposes a seven-step Lark integration flow. Phoenix had no route for any of it,
//! so the frontend's integration page had nothing to talk to.
//!
//! This module implements the **lifecycle as a durable state machine**:
//!
//! `not_installed -> installed -> configuring -> configured -> authorizing -> linked`
//!
//! Every step is guarded: credentials cannot be submitted before configuration starts,
//! authorisation cannot start before credentials exist, and completing an authorisation
//! requires a session that was actually started.
//!
//! Secrets are never accepted or stored here. `config/credentials` takes a
//! `credential_ref` (the id returned by `/api/credentials/submit`) and rejects request
//! bodies containing raw secret fields. The network exchanges themselves (Lark app
//! install, OAuth code exchange) are **not** performed: each response says
//! `state_only: true` and names the step that a real client would perform. Recording
//! intent and refusing to pretend is the honest half of the integration.

use axum::extract::State;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    bad, conflict, journal, ledger_for, map_error, mutate_with_state, new_id, ok, record_json,
    required_str,
};
use crate::AppState;

const LARK: &str = "integration_lark";
const LARK_ID: &str = "lark";

/// Fields that must never be sent to an API route; a reference is required instead.
const FORBIDDEN_SECRETS: [&str; 8] = [
    "app_secret",
    "appsecret",
    "client_secret",
    "clientsecret",
    "password",
    "token",
    "access_token",
    "refresh_token",
];

/// The integration routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/integrations/lark/status", get(status))
        .route("/api/integrations/lark/install", post(install))
        .route("/api/integrations/lark/config/start", post(config_start))
        .route(
            "/api/integrations/lark/config/complete",
            post(config_complete),
        )
        .route(
            "/api/integrations/lark/config/credentials",
            post(config_credentials),
        )
        .route("/api/integrations/lark/auth/start", post(auth_start))
        .route("/api/integrations/lark/auth/complete", post(auth_complete))
}

fn reject_secrets(body: &Value) -> Result<(), Response> {
    for field in FORBIDDEN_SECRETS {
        if body.get(field).is_some() {
            return Err(bad(format!(
                "`{field}` must not be sent to this route; submit it through /api/credentials/submit and pass `credential_ref`"
            )));
        }
    }
    Ok(())
}

async fn current(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::capability_ledger::CapabilityLedger>,
) -> Result<Option<phoenix_storage_surrealdb::capability_ledger::LedgerRecord>, Response> {
    ledger.get(LARK, LARK_ID).await.map_err(map_error)
}

async fn status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match current(&ledger).await {
        Ok(Some(record)) => ok(json!({
            "integration": "lark",
            "state": record.state,
            "record": record_json(&record),
        })),
        Ok(None) => ok(json!({
            "integration": "lark",
            "state": "not_installed",
            "record": Value::Null,
        })),
        Err(response) => response,
    }
}

async fn install(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let existing = match current(&ledger).await {
        Ok(existing) => existing,
        Err(response) => return response,
    };
    if let Some(record) = &existing {
        if record.state != "not_installed" {
            return ok(json!({
                "integration": "lark",
                "state": record.state,
                "changed": false,
                "detail": "already installed; installation is idempotent",
            }));
        }
    }
    let record = json!({
        "installed_at": crate::routes::iso_now(),
        "tenant_ref": body.get("tenant_ref").cloned().unwrap_or(Value::Null),
        "state_only": true,
        "detail": "installation recorded; no Lark app is created by this route",
    });
    let version = existing.as_ref().map(|record| record.version);
    match ledger
        .put(LARK, LARK_ID, "installed", record, version)
        .await
    {
        Ok(record) => {
            let _ = journal(&ledger, LARK, LARK_ID, "lark_installed", json!({})).await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn config_start(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let record = match current(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return conflict("install the integration before configuring it"),
        Err(response) => return response,
    };
    if !matches!(record.state.as_str(), "installed" | "configuring") {
        return conflict(format!(
            "configuration cannot start from `{}`",
            record.state
        ));
    }
    let session_id = new_id("larksession");
    match mutate_with_state(&ledger, LARK, LARK_ID, Some("configuring"), |current| {
        current["config_session"] = json!({
            "session_id": session_id,
            "started_at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                LARK,
                LARK_ID,
                "lark_config_started",
                json!({"session_id": session_id}),
            )
            .await;
            ok(json!({
                "session_id": session_id,
                "state": "configuring",
                "state_only": true,
                "detail": "a configuration session was opened; no Lark tenant is contacted",
                "record": record_json(&record),
            }))
        }
        Err(response) => response,
    }
}

async fn config_complete(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let app_id = match required_str(&body, "app_id") {
        Ok(app_id) => app_id,
        Err(response) => return response,
    };
    let record = match current(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return conflict("install the integration before configuring it"),
        Err(response) => return response,
    };
    if record.state != "configuring" {
        return conflict(format!(
            "configuration cannot complete from `{}`",
            record.state
        ));
    }
    let session_id = record
        .body
        .get("config_session")
        .and_then(|session| session.get("session_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match mutate_with_state(&ledger, LARK, LARK_ID, Some("configured"), |current| {
        current["app_id"] = json!(app_id);
        current["configured_at"] = json!(crate::routes::iso_now());
        if let Some(session) = current.get_mut("config_session") {
            session["completed"] = json!(true);
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                LARK,
                LARK_ID,
                "lark_configured",
                json!({"app_id": app_id, "session_id": session_id}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn config_credentials(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let credential_ref = match required_str(&body, "credential_ref") {
        Ok(credential_ref) => credential_ref,
        Err(response) => return response,
    };
    if let Err(response) = super::validate_credential_reference(&ledger, &credential_ref).await {
        return response;
    }
    let record = match current(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return conflict("install the integration before storing credentials"),
        Err(response) => return response,
    };
    if !matches!(record.state.as_str(), "configured" | "linked") {
        return conflict(format!(
            "credentials require a configured integration; current state is `{}`",
            record.state
        ));
    }
    match mutate_with_state(&ledger, LARK, LARK_ID, None, |current| {
        current["credential_ref"] = json!(credential_ref);
        current["credentials_set_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, LARK, LARK_ID, "lark_credentials_set", json!({})).await;
            ok(json!({
                "state": record.state,
                "credential_ref": credential_ref,
                "note": "only the reference is stored; the secret stays in the credential vault",
            }))
        }
        Err(response) => response,
    }
}

async fn auth_start(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match current(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return conflict("install the integration before authorising it"),
        Err(response) => return response,
    };
    if record.state == "linked" {
        return ok(json!({
            "state": "linked",
            "changed": false,
            "detail": "the integration is already authorised",
        }));
    }
    if record.state != "configured" {
        return conflict(format!(
            "authorisation requires a configured integration; current state is `{}`",
            record.state
        ));
    }
    if record
        .body
        .get("credential_ref")
        .and_then(Value::as_str)
        .is_none()
    {
        return conflict("store credentials before starting authorisation");
    }
    let session_id = new_id("larkauth");
    let scope = body
        .get("scope")
        .cloned()
        .unwrap_or_else(|| json!(["im:message"]));
    match mutate_with_state(&ledger, LARK, LARK_ID, Some("authorizing"), |current| {
        current["auth_session"] = json!({
            "session_id": session_id,
            "scope": scope,
            "started_at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                LARK,
                LARK_ID,
                "lark_auth_started",
                json!({"session_id": session_id}),
            )
            .await;
            ok(json!({
                "session_id": session_id,
                "state": "authorizing",
                "authorization_url": Value::Null,
                "state_only": true,
                "detail": "authorisation session recorded; the OAuth redirect is produced by a configured Lark client, which is not wired here",
                "record": record_json(&record),
            }))
        }
        Err(response) => response,
    }
}

async fn auth_complete(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    let code = match required_str(&body, "code") {
        Ok(code) => code,
        Err(response) => return response,
    };
    let record = match current(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return conflict("install the integration before authorising it"),
        Err(response) => return response,
    };
    if record.state != "authorizing" {
        return conflict(format!(
            "authorisation cannot complete from `{}`; start it first",
            record.state
        ));
    }
    let session_id = record
        .body
        .get("auth_session")
        .and_then(|session| session.get("session_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match mutate_with_state(&ledger, LARK, LARK_ID, Some("linked"), |current| {
        current["linked_at"] = json!(crate::routes::iso_now());
        current["authorization_code_seen"] = json!(!code.is_empty());
        if let Some(session) = current.get_mut("auth_session") {
            session["completed"] = json!(true);
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                LARK,
                LARK_ID,
                "lark_linked",
                json!({"session_id": session_id}),
            )
            .await;
            ok(json!({
                "state": "linked",
                "state_only": true,
                "detail": "the completion was recorded; no token exchange was performed",
                "record": record_json(&record),
            }))
        }
        Err(response) => response,
    }
}
