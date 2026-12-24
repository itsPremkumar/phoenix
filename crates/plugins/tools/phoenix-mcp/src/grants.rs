//! Per-bot MCP grants: which configured MCP servers one bot may use.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use crate::{CallToolResult, McpError, McpRegistry, McpTool};

/// The MCP servers granted to one bot.
///
/// A grant is an allowlist of configured server ids: a server that is not
/// listed is neither visible in the bot's [`McpExposure`] nor dispatchable
/// through [`McpRegistry::call_granted`]. An empty grant set therefore exposes
/// no MCP server at all, which is the safe default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpGrants {
    servers: BTreeSet<String>,
}

impl McpGrants {
    /// A grant set that allows no MCP server.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Build the allowlist from server ids. Blank ids are ignored and
    /// duplicates collapse, so the set is the same allowlist however the bot
    /// metadata repeats itself.
    pub fn from_servers<I, S>(servers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let servers = servers
            .into_iter()
            .map(Into::into)
            .map(|server: String| server.trim().to_string())
            .filter(|server| !server.is_empty())
            .collect();
        Self { servers }
    }

    /// Whether `server_id` may be used by this bot.
    #[must_use]
    pub fn allows(&self, server_id: &str) -> bool {
        self.servers.contains(server_id)
    }

    /// The granted server ids.
    pub fn server_ids(&self) -> impl Iterator<Item = &str> {
        self.servers.iter().map(String::as_str)
    }

    /// Whether no server is granted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }
}

/// The MCP tools one bot may see, grouped by the server that exposes them.
#[derive(Debug, Clone, Default)]
pub struct McpExposure {
    servers: BTreeMap<String, Vec<McpTool>>,
}

impl McpExposure {
    /// Keep only the catalog entries the grants allow.
    #[must_use]
    pub fn from_catalog(catalog: &HashMap<String, Vec<McpTool>>, grants: &McpGrants) -> Self {
        let servers = catalog
            .iter()
            .filter(|(server_id, _)| grants.allows(server_id))
            .map(|(server_id, tools)| (server_id.clone(), tools.clone()))
            .collect();
        Self { servers }
    }

    /// The tools exposed by one server, or `None` when the server is not
    /// visible to this bot.
    pub fn tools(&self, server_id: &str) -> Option<&[McpTool]> {
        self.servers.get(server_id).map(Vec::as_slice)
    }

    /// Every visible server with its tools.
    pub fn servers(&self) -> impl Iterator<Item = (&str, &[McpTool])> {
        self.servers
            .iter()
            .map(|(server_id, tools)| (server_id.as_str(), tools.as_slice()))
    }

    /// Whether `tool_name` is visible on `server_id`.
    #[must_use]
    pub fn contains_tool(&self, server_id: &str, tool_name: &str) -> bool {
        self.tools(server_id)
            .is_some_and(|tools| tools.iter().any(|tool| tool.name == tool_name))
    }

    /// Whether the bot sees no MCP tool at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }
}

impl McpRegistry {
    /// The MCP tools visible to a bot right now: the cached catalog filtered
    /// by its grants. Ungranted servers are never started or listed.
    pub async fn exposure(&self, grants: &McpGrants) -> McpExposure {
        McpExposure::from_catalog(&self.cached_tools().await, grants)
    }

    /// Refresh only the servers a bot is granted, returning its exposure and
    /// one warning per granted server that could not be refreshed.
    pub async fn refresh_granted(&self, grants: &McpGrants) -> (McpExposure, Vec<String>) {
        let mut warnings = Vec::new();
        for server_id in grants.server_ids() {
            self.stale
                .lock()
                .await
                .insert(server_id.to_string(), true);
            if let Err(error) = self.tools(server_id).await {
                warnings.push(format!(
                    "mcp server `{server_id}` could not be refreshed: {error}"
                ));
            }
        }
        (self.exposure(grants).await, warnings)
    }

    /// Dispatch a tool call only when the bot is granted the server.
    ///
    /// # Errors
    ///
    /// Returns an error when the server is not granted or the tool call fails.
    pub async fn call_granted(
        &self,
        grants: &McpGrants,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        if !grants.allows(server_id) {
            return Err(McpError::NotGranted(server_id.to_string()));
        }
        self.call(server_id, tool_name, arguments).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str) -> McpTool {
        McpTool {
            name: name.into(),
            description: format!("{name} tool"),
            input_schema: json!({"type": "object"}),
            annotations: None,
        }
    }

    fn catalog(servers: &[(&str, &[&str])]) -> HashMap<String, Vec<McpTool>> {
        servers
            .iter()
            .map(|(server, tools)| {
                (
                    (*server).to_string(),
                    tools.iter().map(|name| tool(name)).collect(),
                )
            })
            .collect()
    }

    fn tool_names(exposure: &McpExposure, server_id: &str) -> Vec<String> {
        exposure
            .tools(server_id)
            .unwrap_or_default()
            .iter()
            .map(|tool| tool.name.clone())
            .collect()
    }

    #[test]
    fn an_ungranted_bot_sees_none_of_a_granted_servers_tools() {
        let catalog = catalog(&[("s1", &["t1", "t2"])]);
        let bot_a = McpGrants::from_servers(["s1"]);
        let bot_b = McpGrants::none();

        let exposure_a = McpExposure::from_catalog(&catalog, &bot_a);
        assert_eq!(tool_names(&exposure_a, "s1"), vec!["t1", "t2"]);

        let exposure_b = McpExposure::from_catalog(&catalog, &bot_b);
        assert!(exposure_b.tools("s1").is_none());
        assert!(!exposure_b.contains_tool("s1", "t1"));
        assert!(!exposure_b.contains_tool("s1", "t2"));
        assert!(exposure_b.is_empty());
    }

    #[test]
    fn two_servers_stay_isolated_between_two_bots() {
        let catalog = catalog(&[("s1", &["t1"]), ("s2", &["t2"])]);
        let bot_a = McpGrants::from_servers(["s1"]);
        let bot_b = McpGrants::from_servers(["s2"]);

        let exposure_a = McpExposure::from_catalog(&catalog, &bot_a);
        assert!(exposure_a.contains_tool("s1", "t1"));
        assert!(!exposure_a.contains_tool("s2", "t2"));

        let exposure_b = McpExposure::from_catalog(&catalog, &bot_b);
        assert!(exposure_b.contains_tool("s2", "t2"));
        assert!(!exposure_b.contains_tool("s1", "t1"));
    }

    #[test]
    fn grants_ignore_blanks_and_duplicates() {
        let grants = McpGrants::from_servers([" s1 ", "s1", "", "s2"]);
        assert_eq!(grants.server_ids().collect::<Vec<_>>(), vec!["s1", "s2"]);
        assert!(grants.allows("s1"));
        assert!(!grants.allows("s3"));
    }

    #[tokio::test]
    async fn an_ungranted_server_cannot_be_dispatched() {
        let registry = McpRegistry::new();
        // No grant: refused before the registry looks the server up.
        let refusal = registry
            .call_granted(&McpGrants::none(), "s1", "t1", json!({}))
            .await;
        assert!(matches!(refusal, Err(McpError::NotGranted(server)) if server == "s1"));
        // Granted but not configured: the grant check passes and the existing
        // lifecycle reports the missing server instead.
        let missing = registry
            .call_granted(&McpGrants::from_servers(["s1"]), "s1", "t1", json!({}))
            .await;
        assert!(matches!(missing, Err(McpError::NotConfigured(server)) if server == "s1"));
    }

    fn server_config(id: &str) -> crate::McpServerConfig {
        crate::McpServerConfig {
            id: id.into(),
            command: "does-not-exist".into(),
            args: Vec::new(),
            env: HashMap::new(),
            enabled: true,
            allowed_tools: Vec::new(),
            tool_costs: None,
            spend_limit: None,
            cost_unit: None,
            events: None,
            trust: None,
            task_tools: None,
        }
    }

    #[tokio::test]
    async fn refreshing_a_bot_only_starts_the_servers_it_is_granted() {
        let registry = McpRegistry::new();
        registry.register_config(server_config("s1")).await;

        // Without a grant the configured server is never started, so even its
        // broken command cannot produce a warning.
        let (exposure, warnings) = registry.refresh_granted(&McpGrants::none()).await;
        assert!(exposure.is_empty());
        assert!(
            warnings.is_empty(),
            "an ungranted server must not be started: {warnings:?}"
        );

        // With the grant the server is attempted and its failure is reported.
        let (exposure, warnings) = registry
            .refresh_granted(&McpGrants::from_servers(["s1"]))
            .await;
        assert!(exposure.is_empty());
        assert_eq!(
            warnings.len(),
            1,
            "the granted server was attempted: {warnings:?}"
        );
    }
}
