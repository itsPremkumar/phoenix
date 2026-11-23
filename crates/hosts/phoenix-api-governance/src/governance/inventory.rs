use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/intelligence/inventory", get(inventory))
        .route("/api/intelligence/inventory/{registry}", get(describe))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryHealth {
    Ok,
    Degraded,
    Unavailable,
}

impl RegistryHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            RegistryHealth::Ok => "ok",
            RegistryHealth::Degraded => "degraded",
            RegistryHealth::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Registry {
    pub name: &'static str,
    pub kind: &'static str,
    pub count: Option<usize>,
    pub health: RegistryHealth,
    pub detail: String,
}

impl Registry {
    pub fn to_json(&self) -> Value {
        json!({
            "registry": self.name,
            "kind": self.kind,
            "count": self.count,
            "health": self.health.as_str(),
            "detail": self.detail,
        })
    }
}

pub async fn read(state: &AppState) -> Vec<Registry> {
    let mut registries = Vec::new();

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
        None => phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            &format!("no registry named `{}`", name.trim()),
        ),
    }
}
