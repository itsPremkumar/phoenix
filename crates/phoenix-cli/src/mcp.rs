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

/// Run `phoenix mcp refresh`.
///
/// The refresh re-lists every server's tools and reports what changed, so an operator can
/// see that a server added or removed a tool without restarting the process.
pub async fn refresh(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let registry = McpRegistry::new();
    for server in config.tools.mcp_servers {
        registry.register_config(server).await;
    }
    let (catalog, warnings) = registry.refresh().await;
    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    if json {
        let payload: Vec<_> = catalog
            .iter()
            .map(|(server, tools)| {
                serde_json::json!({
                    "server": server,
                    "tools": tools
                        .iter()
                        .map(|tool| serde_json::json!({
                            "name": tool.name,
                            "description": tool.description,
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if catalog.is_empty() {
        println!("(no MCP server answered)");
        return Ok(());
    }
    for (server, tools) in catalog {
        println!("{server}: {} tool(s)", tools.len());
        for tool in tools {
            println!("  {}", tool.name);
        }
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
