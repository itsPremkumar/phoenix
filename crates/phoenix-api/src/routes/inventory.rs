//! The self-knowledge plane: what this Phoenix actually contains.
//!
//! The inventory answers one question honestly: *what is here?* It reads the registries
//! that already exist — the tools, the skills, the MCP servers, the models, the bots, the
//! capabilities, the plugins and the memory — and reports what each one holds.
//!
//! Two rules shape the report:
//!
//! * A registry that could not be read reports `count: null`, never `0`. An unreadable
//!   registry is not an empty one, and a reader must be able to tell the two apart.
//! * A registry that is empty reports `count: 0` and says so. "Nothing is configured" is
//!   a fact worth stating.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::AppState;

/// The inventory routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/intelligence/inventory", get(inventory))
        .route("/api/intelligence/inventory/{registry}", get(describe))
}

/// The health of one registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryHealth {
    /// The registry was read and holds what it should.
    Ok,
    /// The registry was read but is empty or degraded.
    Degraded,
    /// The registry could not be read.
    Unavailable,
}

impl RegistryHealth {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            RegistryHealth::Ok => "ok",
            RegistryHealth::Degraded => "degraded",
            RegistryHealth::Unavailable => "unavailable",
        }
    }
}

/// One registry in the inventory.
#[derive(Debug, Clone)]
pub struct Registry {
    /// The registry's name.
    pub name: &'static str,
    /// What the registry holds.
    pub kind: &'static str,
    /// The number of entries, or `None` when the registry could not be read.
    pub count: Option<usize>,
    /// The health of the registry.
    pub health: RegistryHealth,
    /// A short description of what was found.
    pub detail: String,
}

impl Registry {
    /// The JSON shape of a registry.
    pub fn to_json(&self) -> Value {
        json!({
            "registry": self.name,
            "kind": self.kind,
            // A registry that could not be read reports null, never 0: an empty registry
            // and an unreadable one are different facts.
            "count": self.count,
            "health": self.health.as_str(),
            "detail": self.detail,
        })
    }
}

/// Read every registry.
pub async fn read(state: &AppState) -> Vec<Registry> {
    let mut registries = Vec::new();

    // The tools the model may call.
    let tools = state.tools.specs();
    registries.push(Registry {
        name: "tools",
        kind: "capability",
        count: Some(tools.len()),
        health: if tools.is_empty() {
            RegistryHealth::Degraded
        } else {
            RegistryHealth::Ok
        },
        detail: format!("{} tool(s) are offered to the model", tools.len()),
    });

    // The skills that are installed.
    let skill_dirs = phoenix_skills::default_skill_dirs(
        state
            .config
            .security
            .workspace_roots
            .first()
            .map(|root| root.as_path()),
    );
    let skills = phoenix_skills::discover_skills(&skill_dirs);
    registries.push(Registry {
        name: "skills",
        kind: "capability",
        count: Some(skills.len()),
        health: if skills.is_empty() {
            RegistryHealth::Degraded
        } else {
            RegistryHealth::Ok
        },
        detail: format!("{} skill(s) are installed", skills.len()),
    });

    // The configured MCP servers.
    let mcp_servers = state
        .config
        .tools
        .mcp_servers
        .iter()
        .filter(|server| server.enabled)
        .count();
    registries.push(Registry {
        name: "mcp",
        kind: "extension",
        count: Some(mcp_servers),
        health: if mcp_servers == 0 {
            RegistryHealth::Degraded
        } else {
            RegistryHealth::Ok
        },
        detail: format!("{mcp_servers} MCP server(s) are enabled"),
    });

    // The configured models.
    let models = state.config.models.len();
    registries.push(Registry {
        name: "models",
        kind: "capability",
        count: Some(models),
        health: if models == 0 {
            RegistryHealth::Degraded
        } else {
            RegistryHealth::Ok
        },
        detail: format!("{models} model(s) are configured"),
    });

    // The bots.
    match state.store.list_bots(None, None, 500).await {
        Ok(bots) => registries.push(Registry {
            name: "bots",
            kind: "workforce",
            count: Some(bots.len()),
            health: if bots.is_empty() {
                RegistryHealth::Degraded
            } else {
                RegistryHealth::Ok
            },
            detail: format!("{} bot(s) are registered", bots.len()),
        }),
        Err(_) => registries.push(Registry {
            name: "bots",
            kind: "workforce",
            count: None,
            health: RegistryHealth::Unavailable,
            detail: "the bot registry could not be read".into(),
        }),
    }

    // The capability mesh.
    match state.store.list_capability_records(None).await {
        Ok(records) => registries.push(Registry {
            name: "capabilities",
            kind: "workforce",
            count: Some(records.len()),
            health: if records.is_empty() {
                RegistryHealth::Degraded
            } else {
                RegistryHealth::Ok
            },
            detail: format!("{} capability record(s) are stored", records.len()),
        }),
        Err(_) => registries.push(Registry {
            name: "capabilities",
            kind: "workforce",
            count: None,
            health: RegistryHealth::Unavailable,
            detail: "the capability registry could not be read".into(),
        }),
    }

    // The linked plugins.
    let plugins = state.plugin_statuses.len();
    registries.push(Registry {
        name: "wiring",
        kind: "extension",
        count: Some(plugins),
        health: if plugins == 0 {
            RegistryHealth::Degraded
        } else {
            RegistryHealth::Ok
        },
        detail: format!("{plugins} plugin(s) are mounted"),
    });

    // The stored memory.
    match state.store.search_memory_terms(&[], None, 500).await {
        Ok(memories) => registries.push(Registry {
            name: "memory",
            kind: "memory",
            count: Some(memories.len()),
            health: if memories.is_empty() {
                RegistryHealth::Degraded
            } else {
                RegistryHealth::Ok
            },
            detail: format!("{} memory record(s) are stored", memories.len()),
        }),
        Err(_) => registries.push(Registry {
            name: "memory",
            kind: "memory",
            count: None,
            health: RegistryHealth::Unavailable,
            detail: "the memory registry could not be read".into(),
        }),
    }

    // The persisted goals.
    match state.store.list_goals(500).await {
        Ok(goals) => registries.push(Registry {
            name: "goals",
            kind: "work",
            count: Some(goals.len()),
            health: if goals.is_empty() {
                RegistryHealth::Degraded
            } else {
                RegistryHealth::Ok
            },
            detail: format!("{} goal(s) are persisted", goals.len()),
        }),
        Err(_) => registries.push(Registry {
            name: "goals",
            kind: "work",
            count: None,
            health: RegistryHealth::Unavailable,
            detail: "the goal registry could not be read".into(),
        }),
    }

    registries
}

/// The whole inventory.
async fn inventory(State(state): State<AppState>) -> Response {
    let registries = read(&state).await;
    let unavailable = registries
        .iter()
        .filter(|registry| registry.health == RegistryHealth::Unavailable)
        .count();
    Json(json!({
        "registries": registries.iter().map(|registry| registry.to_json()).collect::<Vec<_>>(),
        "total": registries.len(),
        "unavailable": unavailable,
    }))
    .into_response()
}

/// One registry, read on its own.
async fn describe(
    State(state): State<AppState>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> Response {
    let registries = read(&state).await;
    match registries
        .iter()
        .find(|registry| registry.name == name.trim())
    {
        Some(registry) => Json(registry.to_json()).into_response(),
        None => crate::api_error(
            StatusCode::NOT_FOUND,
            &format!("no registry named `{}`", name.trim()),
        ),
    }
}
