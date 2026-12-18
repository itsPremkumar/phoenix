# Tool execution

## Overview and purpose

Tools are the agent's hands: filesystem, shell, browser, code execution,
documents, voice, web, computer control, MCP tools and plugin-contributed
tools. Every call passes a typed registry, risk classification, permission
policy, optional approval, hooks and an audit/ledger path before and after
execution.

Primary crates: `crates/plugins/tools/*` (18 crates),
`crates/platform/security/*`, and the tool resolution code in
`crates/plugins/agents/phoenix-agent/src/lib.rs`.

## Responsibilities

- Register tools with typed specs and source metadata.
- Enforce permission policy and risk levels.
- Request human approval when required.
- Execute with timeouts, cancellation and output limits.
- Sandbox OS-level execution where configured.
- Screen and redact output before it reaches the model or storage.
- Persist a durable tool ledger and side-effect journal.

## Important types

`ToolSpec`, `ToolOutput`, `ToolDecision`, `RiskLevel`, `ToolSource`
(`crates/kernel/phoenix-core/src/tool.rs:13-236`); `PhoenixTool` trait
(`phoenix-plugin-sdk/src/plugin.rs:11-24`); `ToolRegistry` and policy in
`phoenix-tools`.

## Call lifecycle

```mermaid
sequenceDiagram
  participant A as Agent loop
  participant G as Middleware / hooks
  participant P as Tool policy
  participant L as Ledger + audit
  participant E as Executor / sandbox
  A->>G: tool call (spec, args, risk)
  G->>P: permission decision
  alt approval required
    P-->>A: park run (AwaitingApproval)
    Note over A: resumed by operator approval
  end
  P->>L: begin side effect
  L->>E: invoke with timeout + cancel token
  E-->>L: output (bounded)
  L->>L: record outcome
  L-->>A: screened output
```

Source anchors in `phoenix-agent/src/lib.rs`: `resolve_tool_call`
(`:3978-4290`), approval handling (`:4291-4451`), clarification
(`:4452-4534`), `invoke_tool_with_ledger` (`:1885-2010`), `begin_side_effect`
(`:1770-1807`).

## Tool families

| Family | Crate(s) | Notes |
|---|---|---|
| Registry and builtins | `phoenix-tools` | Typed registry, policy, builtin bundles |
| Filesystem | `phoenix-filesystem` | Path-jailed file tools |
| Shell / process | `phoenix-bash`, `phoenix-unified-exec` | Managed sessions, PTY, pipes, clamped yields |
| Browser | `phoenix-browser` | CDP automation (Obscura default, Chromium fallback) |
| Code mode | `phoenix-code-mode` | Sandboxed JavaScript (Boa) orchestration |
| Apply patch | `phoenix-apply-patch` | Lenient parser + sequential applier |
| Documents / office | `phoenix-documents`, `phoenix-office` | 13 input, 4 output formats |
| Voice / multimodal | `phoenix-voice`, `phoenix-multimodal` | STT/TTS fallback chain; vision, OCR, audio, wake word |
| Computer | `phoenix-computer` | OS GUI automation and screenshots |
| Web | `phoenix-web` | Keyless search, extraction, crawling |
| MCP | `phoenix-mcp`, `phoenix-mcp-tasks` | External MCP tools |
| Skills | `phoenix-skills` | SKILL.md manifests |
| Python | `phoenix-python` | Empty crate (no implementation) |

## Security boundaries

- **Permission policy**: tool decisions from the registry and operator
  permissions; hooks can allow/deny at `PreToolUse`.
- **Approvals**: a gated call parks the run; nothing executes until resumed.
- **Sandbox** (`phoenix-sandbox`): OS-enforced containment on Linux (bwrap),
  macOS (seatbelt) and Windows (job object / restricted token), plus the
  sandbox network proxy. Sandboxing is policy-driven and can be disabled in
  configuration (the production profile disables it by default and relies on
  approvals/read-only workspace).
- **Trust**: MCP servers are configured `trust = "full" | "untrusted"`;
  external process plugin tools are hosted at `Privileged` or higher.
- **Output screening/redaction** before persistence and display.
- **Egress**: outbound proxy and SSRF policy in `phoenix-security`.

## Testing

`phoenix-tools` and the tool crates contribute ~590 test attributes;
`phoenix-platform` process/exec code has its own tests. Sandbox tests are
platform-specific.

## Current limitations

- `phoenix-python` is empty despite its manifest description.
- `phoenix-bash` is config-only; the old `BashPlugin` was never constructed.
- Some plugin-provided tools are defined but never mounted.
- Approval gap: the proactive ticket worker calls `execute_turn` without a
  task link and has no `AwaitingApproval` branch, so a gated tool becomes a
  failed worker report.

## Related documentation

- [`SECURITY_MODEL.md`](SECURITY_MODEL.md)
- [`MCP_A2A_ACP.md`](MCP_A2A_ACP.md)
- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`../user/TOOLS_AND_MCP.md`](../user/TOOLS_AND_MCP.md)
