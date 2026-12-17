use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{delete, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;

use super::{
    bad, journal, load, map_error, mcp_ledger_for, new_id, not_found, ok, record_json, required_str,
};
use crate::AppState;

const SERVER: &str = "mcp_server";
const CACHE: &str = "mcp_cache_reset";

/// The server ledger is configuration, not the running registry.
///
/// The in-process MCP registry and the tool specs registered from it are built
/// at start from the runtime configuration; a ledger write does not rebuild
/// them, so every CRUD response says so instead of implying a live change.
const STAGED_RUNTIME_NOTE: &str = "this endpoint writes the durable MCP configuration \
     ledger only; the running MCP registry and its registered tools are rebuilt at the next \
     start, so the change is staged until then";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/mcp/config", put(replace_config).patch(patch_config))
        .route("/api/mcp/config/server", put(update_server))
        .route(
            "/api/mcp/config/servers/{server_name}",
            delete(delete_server),
        )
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
        "args": server.get("args").cloned().unwrap_or_else(|| json!([])),
        "description": server.get("description").cloned().unwrap_or(Value::Null),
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
    merge_existing: bool,
) -> Result<Value, Response> {
    let servers = match body.get("servers").and_then(Value::as_array) {
        Some(servers) => servers.clone(),
        None => return Err(bad("`servers` must be an array")),
    };
    let mut written = Vec::new();
    for server in &servers {
        let (name, mut record) = server_record(server)?;
        if merge_existing {
            if let Some(existing) = ledger.get(SERVER, &name).await.map_err(map_error)? {
                let mut merged = existing.body;
                for field in [
                    "transport",
                    "command",
                    "args",
                    "description",
                    "url",
                    "credential_ref",
                    "enabled",
                ] {
                    if let Some(value) = server.get(field) {
                        merged[field] = value.clone();
                    }
                }
                merged["name"] = json!(name);
                merged["updated_at"] = json!(crate::routes::iso_now());
                record = merged;
            }
        }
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
    let _ = journal(
        ledger,
        SERVER,
        "config",
        "config_written",
        json!({"written": written.len(), "removed": removed.len()}),
    )
    .await;
    Ok(json!({"written": written, "removed": removed}))
}

async fn replace_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let replace = body
        .get("replace")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match apply(&ledger, &body, replace, false).await {
        Ok(result) => ok(json!({
            "replaced": replace,
            "result": result,
            "applies_on_restart": true,
            "runtime": "staged",
            "detail": if replace {
                "servers absent from the body were deleted"
            } else {
                "upsert only; pass `replace: true` to delete servers omitted from the body"
            },
            "runtime_note": STAGED_RUNTIME_NOTE,
        })),
        Err(response) => response,
    }
}

async fn patch_config(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if body.get("servers").is_none() {
        let name = body
            .get("server_name")
            .or_else(|| body.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let Some(name) = name else {
            return bad("expected `servers` array or a non-empty `server_name`/`name`");
        };
        let Some(enabled) = body.get("enabled").and_then(Value::as_bool) else {
            return bad("`enabled` must be a boolean when toggling one server");
        };
        if let Err(response) = load(&ledger, SERVER, name).await {
            return response;
        }
        let mut merged = match ledger.get(SERVER, name).await {
            Ok(Some(record)) => record.body.clone(),
            Ok(None) => return not_found(format!("MCP server `{name}`")),
            Err(error) => return map_error(error),
        };
        merged["enabled"] = json!(enabled);
        merged["updated_at"] = json!(crate::routes::iso_now());
        return match upsert(&ledger, name, merged).await {
            Ok(()) => {
                let _ = journal(
                    &ledger,
                    SERVER,
                    name,
                    "server_enabled_changed",
                    json!({"enabled": enabled}),
                )
                .await;
                match ledger.get(SERVER, name).await {
                    Ok(Some(record)) => ok(json!({
                        "patched": true,
                        "server": record_json(&record),
                        "applies_on_restart": true,
                        "runtime": "staged",
                        "runtime_note": STAGED_RUNTIME_NOTE,
                    })),
                    Ok(None) => not_found(format!("MCP server `{name}`")),
                    Err(error) => map_error(error),
                }
            }
            Err(response) => response,
        };
    }
    match apply(&ledger, &body, false, true).await {
        Ok(result) => ok(json!({
            "patched": true,
            "result": result,
            "applies_on_restart": true,
            "runtime": "staged",
            "runtime_note": STAGED_RUNTIME_NOTE,
        })),
        Err(response) => response,
    }
}

async fn update_server(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match mcp_ledger_for(&state, &principal) {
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
    for key in [
        "transport",
        "command",
        "args",
        "description",
        "url",
        "credential_ref",
        "enabled",
    ] {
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
                Ok(Some(record)) => {
                    let mut value = record_json(&record);
                    value["applies_on_restart"] = json!(true);
                    value["runtime"] = json!("staged");
                    value["runtime_note"] = json!(STAGED_RUNTIME_NOTE);
                    ok(value)
                }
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
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.delete(SERVER, &server_name).await {
        Ok(true) => {
            let _ = journal(&ledger, SERVER, &server_name, "server_deleted", json!({})).await;
            // The registry is built from runtime configuration at start, not
            // from this ledger, so report truthfully whether a live entry with
            // the same id still serves its tools.
            let live_registry_entry = state
                .tools
                .mcp_registry()
                .configured_servers()
                .await
                .iter()
                .any(|server| server.id.as_str() == server_name.as_str());
            ok(json!({
                "name": server_name,
                "deleted": true,
                "applies_on_restart": true,
                "runtime": "staged",
                "live_registry_entry": live_registry_entry,
                "runtime_note": if live_registry_entry {
                    "the running MCP registry still serves a server with this id and its tools until restart; only the ledger row was deleted"
                } else {
                    STAGED_RUNTIME_NOTE
                },
            }))
        }
        Ok(false) => not_found(format!("server `{server_name}`")),
        Err(error) => map_error(error),
    }
}

async fn reset_cache(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let (stopped_sessions, cleared_catalogs) =
        state.tools.mcp_registry().reset_cached_sessions().await;
    let id = new_id("mcpcache");
    let record = json!({
        "state_only": false,
        "cleared": true,
        "stopped_sessions": stopped_sessions,
        "cleared_catalogs": cleared_catalogs,
        "detail": "MCP sessions were stopped and cached tool catalogs cleared; the next lookup reconnects and discovers tools",
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put_and_append_event(
            CACHE,
            &id,
            "completed",
            record,
            Some(0),
            "mcp_cache_reset",
            json!({"stopped_sessions": stopped_sessions, "cleared_catalogs": cleared_catalogs}),
        )
        .await
    {
        Ok((record, _)) => ok(json!({
            "success": true,
            "reset": true,
            "cleared": true,
            "state_only": false,
            "stopped_sessions": stopped_sessions,
            "cleared_catalogs": cleared_catalogs,
            "message": "MCP sessions and cached tools were reset; tools reload on next use.",
            "record": record_json(&record),
        })),
        Err(error) => {
            tracing::error!(request_id = id, %error, "MCP cache was reset but its durable receipt failed");
            ok(json!({
                "success": true,
                "reset": true,
                "cleared": true,
                "state_only": false,
                "stopped_sessions": stopped_sessions,
                "cleared_catalogs": cleared_catalogs,
                "message": "MCP sessions and cached tools were reset; the durable receipt could not be recorded.",
                "journal_error": error.public_message(),
            }))
        }
    }
}
