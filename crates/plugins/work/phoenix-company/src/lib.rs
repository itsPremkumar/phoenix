//! Phoenix Company OS Plugin (`phoenix.company.core`).

pub mod api;
pub mod domain;
pub mod services;
pub mod storage;

pub use api::create_company_router;
pub use api::router::create_router;
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest};
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Default)]
pub struct CompanyPlugin {
    service: Option<Arc<CompanyService>>,
}

impl CompanyPlugin {
    pub const ID: &'static str = "phoenix.company.core";
    pub const SERVICE: &'static str = "phoenix.company.service";

    pub fn new() -> Self {
        Self { service: None }
    }

    pub fn with_service(mut self, service: Arc<CompanyService>) -> Self {
        self.service = Some(service);
        self
    }
}

struct CompanyManageTool {
    service: Arc<CompanyService>,
}

#[async_trait]
impl PhoenixTool for CompanyManageTool {
    fn plugin_id(&self) -> &str {
        CompanyPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "company_os_manage",
            "Create, inspect, edit, or delete autonomous companies; list archetypes; list employees; or hire a bot into a company in Phoenix Company OS.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list_companies", "list_archetypes", "create_company", "get_company", "update_company", "delete_company", "list_employees", "hire_employee"]
                    },
                    "company_id": { "type": "string" },
                    "name": { "type": "string" },
                    "prompt": { "type": "string" },
                    "description": { "type": "string" },
                    "archetype": { "type": "string" },
                    "autonomy_tier": { "type": "string" },
                    "budget_daily_usd": { "type": "number" },
                    "bot_name": { "type": "string" },
                    "role_id": { "type": "string" },
                    "department_id": { "type": "string" }
                },
                "required": ["action"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["company".into(), "organization".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list_companies");
        match action {
            "list_companies" => match self.service.list_companies().await {
                Ok(companies) => ToolOutput::ok(format!("Found {} companies", companies.len()))
                    .with_structured(json!({ "companies": companies })),
                Err(err) => ToolOutput::error(format!("Failed to list companies: {err}")),
            },
            "list_archetypes" => {
                let archetypes = self.service.list_archetypes();
                ToolOutput::ok(format!("Found {} archetypes", archetypes.len()))
                    .with_structured(json!({ "archetypes": archetypes }))
            }
            "create_company" => {
                let Some(name) = arguments["name"].as_str() else {
                    return ToolOutput::error("name is required for create_company");
                };
                let prompt = arguments["prompt"]
                    .as_str()
                    .unwrap_or("Autonomous organization");
                let archetype = arguments["archetype"].as_str().map(String::from);
                match self
                    .service
                    .create_company(CreateCompanyParams {
                        name: name.to_string(),
                        prompt: prompt.to_string(),
                        archetype,
                        autonomy_tier: None,
                        budget_daily_usd: None,
                    })
                    .await
                {
                    Ok(co) => {
                        ToolOutput::ok(format!("Created company '{}' ({})", co.name, co.company_id))
                            .with_structured(serde_json::to_value(co).unwrap_or_default())
                    }
                    Err(err) => ToolOutput::error(format!("Failed to create company: {err}")),
                }
            }
            "list_employees" => {
                let company_id = arguments["company_id"].as_str().unwrap_or("default");
                match self.service.list_employees(company_id).await {
                    Ok(employees) => ToolOutput::ok(format!("Found {} employees", employees.len()))
                        .with_structured(json!({ "employees": employees })),
                    Err(err) => ToolOutput::error(format!("Failed to list employees: {err}")),
                }
            }
            "get_company" => {
                let Some(company_id) = arguments["company_id"].as_str() else {
                    return ToolOutput::error("company_id is required for get_company");
                };
                match self.service.get_company(company_id).await {
                    Ok(co) => ToolOutput::ok(format!("Company '{}'", co.name))
                        .with_structured(serde_json::to_value(co).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to get company: {err}")),
                }
            }
            "update_company" => {
                let Some(company_id) = arguments["company_id"].as_str() else {
                    return ToolOutput::error("company_id is required for update_company");
                };
                match self
                    .service
                    .update_company(
                        company_id,
                        arguments["name"].as_str().map(str::to_string),
                        arguments["description"].as_str().map(str::to_string),
                        arguments["autonomy_tier"].as_str().map(str::to_string),
                        arguments["budget_daily_usd"].as_f64(),
                    )
                    .await
                {
                    Ok(co) => ToolOutput::ok(format!("Updated company '{}'", co.name))
                        .with_structured(serde_json::to_value(co).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to update company: {err}")),
                }
            }
            "delete_company" => {
                let Some(company_id) = arguments["company_id"].as_str() else {
                    return ToolOutput::error("company_id is required for delete_company");
                };
                match self.service.delete_company(company_id).await {
                    Ok(true) => ToolOutput::ok(format!("Deleted company '{company_id}'")),
                    Ok(false) => {
                        ToolOutput::error(format!("Company '{company_id}' not found"))
                    }
                    Err(err) => ToolOutput::error(format!("Failed to delete company: {err}")),
                }
            }
            "hire_employee" => {
                let Some(company_id) = arguments["company_id"].as_str() else {
                    return ToolOutput::error("company_id is required for hire_employee");
                };
                let Some(bot_name) = arguments["bot_name"].as_str() else {
                    return ToolOutput::error("bot_name is required for hire_employee");
                };
                let role_id = arguments["role_id"]
                    .as_str()
                    .unwrap_or("specialist")
                    .to_string();
                let department_id = arguments["department_id"]
                    .as_str()
                    .unwrap_or("operations")
                    .to_string();
                match self
                    .service
                    .hire_employee(company_id, bot_name, &role_id, &department_id)
                    .await
                {
                    Ok(emp) => ToolOutput::ok(format!(
                        "Hired bot '{bot_name}' into '{company_id}' ({})",
                        emp.employment_id
                    ))
                    .with_structured(serde_json::to_value(emp).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to hire employee: {err}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported company action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for CompanyPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("system", "company"));
        manifest.capabilities.extend([
            "company.os".into(),
            "company.archetypes".into(),
            "company.hierarchy".into(),
            "company.workforce".into(),
            "company.apex".into(),
            "company.releases".into(),
        ]);
        manifest.requested_permissions.extend([
            "system.company".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if let Some(service) = &self.service {
            let _ = context.register_service(Self::SERVICE, Arc::clone(service));
            let _ = context.register_tool(Arc::new(CompanyManageTool {
                service: Arc::clone(service),
            }));
            // The Company OS HTTP surface is plugin-owned and required; a host that cannot
            // mount it fails this activation instead of hiding the surface.
            context
                .register_required_route(
                    format!("/api/plugins/{}/v1", Self::ID),
                    crate::create_company_router(Arc::clone(service)),
                )
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(plugin = Self::ID, "company plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "company plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
