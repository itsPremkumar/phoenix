//! Host-side runtime composition for the `phoenix tui` command.

use anyhow::Result;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;

/// Composed runtime services consumed by the CLI terminal interface.
///
/// Keeping construction here makes the CLI the owner of runtime composition and gives the
/// presentation layer a single seam to replace when it moves onto the agent TUI session API.
pub(crate) struct TuiRuntimeAdapter {
    agent: AgentRunner,
    store: Store,
    _plugin_host: phoenix_plugins::PluginHost,
    _statuses: Vec<phoenix_plugins::PluginStatus>,
}

impl TuiRuntimeAdapter {
    /// Construct the model, tool, approval, and storage services used by the current CLI TUI.
    pub(crate) async fn build(config: &Config) -> Result<Self> {
        let (store, _ephemeral) = crate::exec::open_store(config, false).await?;
        let usage_sink = Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
        let models = phoenix_models::build_router(config, Some(usage_sink), None)
            .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
        let (tools, plugin_host, statuses) =
            crate::setup::build_tooling(config, store.clone(), false)
                .await
                .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
        let reviewer = crate::setup::guardian_approval_reviewer(config, &models);
        let mut agent = AgentRunner::new(store.clone(), config.clone(), models, tools);
        if let Some(reviewer) = reviewer {
            agent = agent.with_approval_reviewer(reviewer);
        }
        Ok(Self {
            agent,
            store,
            _plugin_host: plugin_host,
            _statuses: statuses,
        })
    }

    pub(crate) fn agent_and_store(&mut self) -> (&mut AgentRunner, &Store) {
        (&mut self.agent, &self.store)
    }
}
