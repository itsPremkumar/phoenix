//! MCP configuration: replace, patch, upsert, delete and cache reset.
//!
//! `parity::surfaces` serves the read side (`GET /api/mcp/config`,
//! `GET/POST /api/mcp/config/servers`). This module completes the write contract the
//! frontend uses: replace the whole configuration, patch it, update one server, delete
//! one server, and reset the tool cache.
//!
//! Semantics that matter:
//!
//! * **PUT replaces.** Servers absent from the body are deleted, but only when the body
//!   says `"replace": true` - an accidental PUT of one server must not silently remove
//!   the rest. PATCH never deletes.
//! * **Secrets are refused.** A server may carry `credential_ref`, never a token.
//! * **Reset is recorded.** Phoenix has no process-local MCP tool cache to drop, so the
//!   route records the request and says it had no cache to clear rather than pretending
//!   it refreshed anything.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{delete, patch, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::CapabilityLedger;

use super::{
    bad, created, journal, ledger_for, load, map_error, new_id, not_found, ok, record_json, required_str,
};
use crate::AppState;

const SERVER: &str = "mcp_server";
const CACHE: &str = "mcp_cache_reset";

/// The MCP write routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/mcp/config", put(replace_config).patch(patch_config))
        .route("/api/mcp/config/server", put(update_server))
        .route("/api/mcp/config/servers/{server_name}", delete(delete_server))
        .route("/api/mcp/cache/reset", post(reset_cache))
}

fn reject_secrets(server: &Value) -> Result<(), Response> {
    for field in ["api_key", "token", "secret", "password", "access_token"] {
        if server.get(field).is_some() {
            return Err(bad(format!(
                "`{field}` must not be sent; submit it through /api/credentials/submit and pass `credential_ref`"
            )));
        }
    }
    Ok(())
}

fn server_record(server: &Value) -> Result<(String, Value), Response> {
    let name = match server.get("name").and_then(Value::as_str) {
        Some(name) if !name.trim().is_empty() => name.trim().to_owned(),
        _ => return Err(bad("every server needs a `name`")),
    };
    if let Err(response) = reject_secrets(server) {
        return Err(response);
    }
    let record = json!({
        "name": name,
        "transport": server.get("transport").cloned().unwrap_or(json!("stdio")),
        "command": server.get("command").cloned().unwrap_or(Value::Null),
        "url": server.get("url").cloned().unwrap_or(Value::Null),
        "credential_ref": server.get("credential_ref").cloned().unwrap_or(Value::Null),
        "enabled": server.get("enabled").cloned().unwrap_or(json!(true)),
        "updated_at": crate::routes::iso_now(),
    });
    Ok((name, record))
}

async fn upsert(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    name: &str,
    record: Value,
) -> Result<(), Response> {
    let existing = ledger.get(SERVER, name).await.map_err(map_error)?;
    let version = existing.as_ref().map(|record| record.version);
    ledger
        .put(SERVER, name, "configured", record, version)
        .await
        .map_err(map_error)?;
    Ok(())
}

async fn apply(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    body: &Value,
    allow_delete: bool,
) -> Result<Value, Response> {
    let servers = match body.get("servers").and_then(Value::as_array) {
        Some(servers) => servers.clone(),
        None => return Err(bad("`servers` must be an array")),
    };
    let mut written = Vec::new();
    for server in &servers {
        let (name, record) = server_record(server)?;
        if let Some(credential_ref) = record.get("credential_ref").and_then(Value::as_str) {
            super::validate_credential_reference(ledger, credential_ref).await?;
        }
        upsert(ledger, &name, record).await?;
        written.push(name);
    }
    let mut removed = Vec::new();
    if allow_delete {
        let existing = ledger.list(SERVER, None, 200).await.map_err(map_error)?;
        for record in existing {
            if !written.iter().any(|name| name == &record.record_id) {
                if ledger
                    .delete(SERVER, &record.record_id)
                    .await
                    .map_err(map_error)?
                {
                    removed.push(record.record_id);
                }
            }
        }
    }
    let _ = journal(ledger, SERVER, "config", "config_written",
        json!({"written": written.len(), "removed": removed.len()})).await;
    Ok(json!({"written": written, "removed": removed}))
}

async fn replace_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let replace = body.get("replace").and_then(Value::as_bool).unwrap_or(false);
    match apply(&ledger, &body, replace).await {
        Ok(result) => ok(json!({
            "replaced": replace,
            "result": result,
            "detail": if replace {
                "servers absent from the body were deleted"
            } else {
                "upsert only; pass `replace: true` to delete servers omitted from the body"
            },
        })),
        Err(response) => response,
    }
}

async fn patch_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match apply(&ledger, &body, false).await {
        Ok(result) => ok(json!({"patched": true, "result": result})),
        Err(response) => response,
    }
}

async fn update_server(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, SERVER, &name).await {
        return response;
    }
    let mut merged = match ledger.get(SERVER, &name).await {
        Ok(Some(record)) => record.body.clone(),
        Ok(None) => json!({}),
        Err(error) => return map_error(error),
    };
    if let Err(response) = reject_secrets(&body) {
        return response;
    }
    for key in ["transport", "command", "url", "credential_ref", "enabled"] {
        if let Some(value) = body.get(key) {
            merged[key] = value.clone();
        }
    }
    if let Some(credential_ref) = merged.get("credential_ref").and_then(Value::as_str) {
        if let Err(response) = super::validate_credential_reference(&ledger, credential_ref).await {
            return response;
        }
    }
    merged["name"] = json!(name);
    merged["updated_at"] = json!(crate::routes::iso_now());
    match upsert(&ledger, &name, merged).await {
        Ok(()) => {
            let _ = journal(&ledger, SERVER, &name, "server_updated", json!({})).await;
            match ledger.get(SERVER, &name).await {
                Ok(Some(record)) => ok(record_json(&record)),
                Ok(None) => not_found(format!("server `{name}`")),
                Err(error) => map_error(error),
            }
        }
        Err(response) => response,
    }
}

async fn delete_server(
    State(state): State<AppState>,
    principal: Principal,
    Path(server_name): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.delete(SERVER, &server_name).await {
        Ok(true) => {
            let _ = journal(&ledger, SERVER, &server_name, "server_deleted", json!({})).await;
            ok(json!({"name": server_name, "deleted": true}))
        }
        Ok(false) => not_found(format!("server `{server_name}`")),
        Err(error) => map_error(error),
    }
}

async fn reset_cache(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = new_id("mcpcache");
    let record = json!({
        "state_only": true,
        "cleared": false,
        "detail": "Phoenix keeps no process-local MCP tool cache, so there was nothing to clear; the request is recorded",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(CACHE, &id, "recorded", record, Some(0)).await {
        Ok(_) => created(json!({
            "reset": true,
            "cleared": false,
            "state_only": true,
            "detail": "no process-local MCP tool cache exists to clear",
        })),
        Err(error) => map_error(error),
    }
}
