# MCP, A2A, ACP and channels

## Overview

Phoenix speaks several agent protocols. Each is a separate plugin/library with
a different maturity level.

| Protocol | Crate | What it is | Maturity |
|---|---|---|---|
| MCP | `phoenix-mcp`, `phoenix-mcp-tasks` | Model Context Protocol client over stdio JSON-RPC, bundled servers, task types | Implemented; MCP tools are registered through the normal tool registry |
| A2A | `phoenix-a2a` | Agent-to-Agent compatibility surface: agent card + JSON-RPC subset | Implemented compatibility subset |
| ACP | `phoenix-acp` | Agent Client Protocol: Phoenix acts as an ACP agent over JSON-RPC 2.0 | Implemented adapter (`phoenix acp`) |
| Channels | `phoenix-channels` | Messaging manager, adapters, delivery outbox | Implemented plugin |
| Phoenix Link | `phoenix-link` | End-to-end-encrypted agent-to-agent messaging over public relays | Config-gated; 0 tests in crate |
| App-server | `phoenix-cli/src/server/app_server.rs` | JSON-RPC over stdio / Unix socket / Windows named pipe | Partial method set |

## MCP

- Configure servers in `phoenix.toml` under `[[tools.mcp_servers]]`
  (`phoenix.toml.example` documents allowlists, per-tool costs, spend limits
  and `trust = "full" | "untrusted"`).
- Tools appear as `mcp.<server>.<tool>` in the ordinary `ToolRegistry`
  (`phoenix-tools/src/lib.rs:1673-1722`).
- `phoenix mcp list` / `phoenix mcp serve` are the CLI surfaces.
- `phoenix-mcp-tasks` provides the MCP task protocol and is wired in the server
  and exposed by `phoenix-api-integrations`.

## A2A

`phoenix-a2a` implements an agent card and a JSON-RPC subset for
agent-to-agent compatibility. It is a plugin surface, not a full A2A
implementation.

## ACP

`phoenix-acp` implements the Agent Client Protocol server side; the CLI
command `phoenix acp` starts it over stdio with the real agent backend.

## Channels

`phoenix-channels` supplies a messaging manager, channel adapters and a
delivery outbox, mounted as a plugin with route contributions. Channel
integrations are configured through the messaging section of `phoenix.toml`.

## Phoenix Link

End-to-end-encrypted agent-to-agent messaging over public relays, enabled by
configuration. It is the least tested integration crate (0 tests).

## Security notes

- MCP servers are external processes; trust is explicit per server, and tool
  risk is assigned by the registry.
- External plugin processes (not MCP) use JSON-RPC over stdio too, with a
  SHA-256 catalog pin and no signature.
- Protocol listeners bind to loopback by default like every other listener.

## Current limitations

- A2A is a compatibility subset, not the complete specification.
- Phoenix Link has no crate tests.
- App-server JSON-RPC exposes a partial method set (initialize,
  conversation creation, subscribe/unsubscribe, thread read/loaded list,
  shutdown).

## Related documentation

- [`TOOL_EXECUTION.md`](TOOL_EXECUTION.md)
- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
- [`../user/TOOLS_AND_MCP.md`](../user/TOOLS_AND_MCP.md)
