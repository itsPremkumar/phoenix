//! `phoenix mcp` — inspect and call Model Context Protocol servers.

use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_mcp::{McpRegistry, McpServerConfig};

/// Run `phoenix mcp list`.
pub async fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let servers = config.tools.mcp_servers;
    if json {
        let payload: Vec<_> = servers
            .iter()
            .map(|server| {
                serde_json::json!({
                    "id": server.id,
                    "command": server.command,
                    "args": server.args,
                    "enabled": server.enabled,
                    "allowed_tools": server.allowed_tools,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if servers.is_empty() {
        println!("(no MCP servers configured; add [[tools.mcp_servers]] to phoenix.toml)");
        return Ok(());
    }
    for server in &servers {
        println!(
            "{:<24} {:<20} {}",
            server.id,
            server.command,
            if server.enabled {
                "enabled"
            } else {
                "disabled"
            }
        );
    }
    Ok(())
}

/// Run `phoenix mcp call SERVER TOOL [JSON]`.
pub async fn call(server_id: &str, tool: &str, arguments: &str) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let server: McpServerConfig = config
        .tools
        .mcp_servers
        .into_iter()
        .find(|server| server.id == server_id)
        .ok_or_else(|| anyhow::anyhow!("MCP server `{server_id}` is not configured"))?;
    let arguments: serde_json::Value = if arguments.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(arguments)
            .map_err(|error| anyhow::anyhow!("arguments are not valid JSON: {error}"))?
    };
    let registry = McpRegistry::new();
    registry.register_config(server).await;
    match registry.call(server_id, tool, arguments).await {
        Ok(result) => {
            for content in result.content {
                println!("{}", content.text);
            }
            if result.is_error {
                bail!("the MCP tool reported an error");
            }
            Ok(())
        }
        Err(error) => bail!("MCP call failed: {error}"),
    }
}
