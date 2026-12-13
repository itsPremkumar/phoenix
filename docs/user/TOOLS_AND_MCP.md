# Tools and MCP

## Tool families

| Tool | Crate | Notes |
|---|---|---|
| Filesystem | `phoenix-filesystem` | Path-jailed read/write/list |
| Shell / processes | `phoenix-bash`, `phoenix-unified-exec` | Managed sessions, PTY, pipes |
| Browser | `phoenix-browser` | CDP automation |
| Code mode | `phoenix-code-mode` | Sandboxed JavaScript orchestration |
| Apply patch | `phoenix-apply-patch` | Structured multi-file edits |
| Documents / office | `phoenix-documents`, `phoenix-office` | PDF/DOCX/XLSX and friends |
| Voice / multimodal | `phoenix-voice`, `phoenix-multimodal` | STT/TTS, vision, OCR, wake word |
| Computer | `phoenix-computer` | GUI automation, screenshots |
| Web | `phoenix-web` | Keyless search, extract, crawl |
| Skills | `phoenix-skills` | `SKILL.md` manifests |
| MCP | `phoenix-mcp`, `phoenix-mcp-tasks` | External MCP servers |

Tool availability depends on the bot profile and plugin composition.
`phoenix-python` is currently an empty crate.

## Permissions and approvals

- Each tool has a spec and a risk level.
- Permission policy and hooks can allow/deny each call.
- A gated call parks the run until you approve it (`--approve-for-me` /
  `--dangerously-bypass-approvals-and-sandbox` change the posture; use them
  deliberately).
- Output is screened/redacted before it reaches the model or storage.
- Optional OS sandboxing (`-s/--sandbox`, `[security]`) contains execution on
  Linux/macOS/Windows.

## MCP

Phoenix is an MCP client over stdio JSON-RPC. Configure servers in
`phoenix.toml`:

```toml
[[tools.mcp_servers]]
# name, command/args, trust, allowlist, per-tool costs, spend limits
# see phoenix.toml.example lines 740-759 for the authoritative field list
```

Key concepts (documented in the template):

- **Trust**: `trust = "full"` or `"untrusted"` controls what the server's tools
  may do.
- **Allowlists**: restrict which MCP tools are exposed.
- **Costs and spend limits**: per-tool costs and a spend cap.

```powershell
phoenix mcp list
phoenix mcp serve
phoenix mcp --help      # 5 subcommands in the current CLI
```

MCP tools appear as `mcp.<server>.<tool>` in the tool registry.

## Protocol integrations

Beyond MCP:

- **A2A** (`phoenix-a2a`): agent card + JSON-RPC compatibility subset.
- **ACP** (`phoenix-acp`): `phoenix acp` runs Phoenix as an ACP agent.
- **Channels** (`phoenix-channels`): messaging adapters.
- **Phoenix Link** (`phoenix-link`): encrypted agent-to-agent messaging over
  relays, when enabled.

## Plugins

Tools can also come from plugin crates. See
[`../development/PLUGIN_DEVELOPMENT.md`](../development/PLUGIN_DEVELOPMENT.md)
and [`../architecture/PLUGIN_SYSTEM.md`](../architecture/PLUGIN_SYSTEM.md).

## Related documentation

- [`../architecture/TOOL_EXECUTION.md`](../architecture/TOOL_EXECUTION.md)
- [`../architecture/MCP_A2A_ACP.md`](../architecture/MCP_A2A_ACP.md)
- [`CONFIGURATION.md`](CONFIGURATION.md)
