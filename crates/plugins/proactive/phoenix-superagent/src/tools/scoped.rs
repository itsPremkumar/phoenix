//! One registered tool identity, dispatched to its host-owned project context.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixTool, PhoenixToolContext};
use serde_json::Value;

use crate::SuperagentRepository;

pub struct ScopedSuperagentTool {
    default: Arc<dyn PhoenixTool>,
    projects: Vec<(SuperagentRepository, Arc<dyn PhoenixTool>)>,
}

impl ScopedSuperagentTool {
    pub fn new(
        default: Arc<dyn PhoenixTool>,
        projects: Vec<(SuperagentRepository, Arc<dyn PhoenixTool>)>,
    ) -> Result<Self, String> {
        if projects.iter().any(|(_, tool)| {
            tool.spec().name != default.spec().name || tool.plugin_id() != default.plugin_id()
        }) {
            return Err("scoped tools must preserve one canonical tool identity".into());
        }
        Ok(Self { default, projects })
    }
}

#[async_trait]
impl PhoenixTool for ScopedSuperagentTool {
    fn plugin_id(&self) -> &str {
        self.default.plugin_id()
    }
    fn spec(&self) -> phoenix_core::ToolSpec {
        self.default.spec()
    }
    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        self.default.execute(arguments).await
    }
    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        if let Some(scope) = context.scope_id.as_deref() {
            if scope == "local" {
                return self.default.execute_with_context(arguments, context).await;
            }
            let matching: Vec<_> = self
                .projects
                .iter()
                .filter(|(repository, _)| repository.scope_id() == scope)
                .collect();
            if matching.len() != 1 {
                return phoenix_core::ToolOutput::error(
                    "host tool scope has no unique active project provider",
                );
            }
            return matching[0].1.execute_with_context(arguments, context).await;
        }
        let mut selected = None;
        for (repository, tool) in &self.projects {
            match repository.runtime_binding_for_context(context).await {
                Ok(Some(_)) if selected.is_none() => selected = Some(tool),
                Ok(Some(_)) => {
                    return phoenix_core::ToolOutput::error(
                        "caller is ambiguously bound to more than one project",
                    )
                }
                Ok(None) => {}
                Err(error) => return phoenix_core::ToolOutput::error(error),
            }
        }
        match selected {
            Some(tool) => tool.execute_with_context(arguments, context).await,
            None => self.default.execute_with_context(arguments, context).await,
        }
    }
}
