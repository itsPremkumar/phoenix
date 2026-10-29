# Source bundle promotion candidates

This is a dependency-based review of the feature bundles in `source-bundles/`. “Promote” means copy/adapt into the outer Phoenix workspace; it does **not** mean the feature is verified, production-ready, or safe to wire without tests. The source bundles retain upstream dependencies, and no builds were run for this review.

## Latest review result

The remaining source-bundle manifests were checked for direct sibling-crate dependencies. There are no further low-coupling packages that should be added to the outer workspace now. The small standalone candidates have already been promoted, are already represented by an outer package, or are deliberately held back because they are no-op macros, another service's generated API types, or Prime Agent-specific telemetry. The useful MCP, shell, plugin, subagent, and sandbox code remains eligible as dependency groups described below; promoting single members would leave broken or misleading partial integrations.

## Already represented outside

These already have Phoenix package folders in the outer workspace; avoid adding another copy:

`phoenix-command-analysis`, `phoenix-sanitization`, `phoenix-mcp-guidance`, `phoenix-terminal-tool-display`, `phoenix-terminal-workspace`, `phoenix-usage-types`, `phoenix-update-core`, `phoenix-process-hardening`, `phoenix-diagnostics`, `phoenix-file-watcher`, `phoenix-terminal-detection`, `phoenix-ansi-escape`, `phoenix-async-utils`, `phoenix-file-search`, `phoenix-collaboration-mode-templates`, `phoenix-agent-runtime`, `phoenix-experimental-api-macros`, `phoenix-bwrap`, `phoenix-agent-types`, `phoenix-keyring-store`, `phoenix-otel-trace-websocket`, and `phoenix-tcp-tunnel`.

`phoenix-mcp-guidance` is a guidance-normalization helper; it is not the full MCP client/server runtime.

## Newly promoted from source bundles

The five low-coupling candidates listed above have been copied to the outer workspace with explicit manifests. They remain uncompiled and unintegrated. Bubblewrap is Linux-only; keyring needs native OS services; trace export needs server/auth wiring; the TCP tunnel has pinned Git dependencies and needs network security review. Agent types may overlap types in the promoted agent runtime and should be reconciled before production use.

## Useful features that move only as dependency groups

These are good reuse candidates, but copying one crate alone will leave unresolved upstream types, APIs, or policy. Promote the group behind Phoenix-owned interfaces.

### MCP clients, servers, and extensions

`phoenix-mcp`, `phoenix-ext-mcp`, `phoenix-rmcp-client`, `phoenix-connectors`, `phoenix-ext-connectors`, `phoenix-ext-extension-api`, `phoenix-core-plugin-common`, `phoenix-plugin`, `phoenix-http-client`, `phoenix-protocol`, `phoenix-config`, `phoenix-secrets`, and `phoenix-network-proxy`.

The broad client crate also includes authentication, keyring, process transport, and network policy. The `phoenix-mcp` package is a small Codex MCP layer, while the richer client/extension crates depend on the larger runtime.

### Shell execution, approvals, and patching

`phoenix-shell-command`, `phoenix-exec`, `phoenix-exec-server`, `phoenix-exec-server-protocol`, `phoenix-execpolicy`, `phoenix-apply-patch`, `phoenix-file-system`, `phoenix-sandboxing`, `phoenix-network-proxy`, and the already promoted `phoenix-process-hardening`.

Keep command parsing, authorization, process supervision, filesystem confinement, and sandbox enforcement as separate Phoenix interfaces. `phoenix-shell-command` and `phoenix-exec-server` are tightly coupled to Codex protocol/path types.

### Sandbox backends

Linux: `phoenix-linux-sandbox`, `phoenix-bwrap`, `phoenix-sandboxing`, `phoenix-network-proxy`, and `phoenix-process-hardening`.

Windows: `phoenix-mxc-sandbox`, `phoenix-sandboxing`, `phoenix-network-proxy`, and `phoenix-process-hardening`.

The Linux backend depends on Linux kernel features and tools. The Windows backend depends on Microsoft sandbox APIs and Windows-specific policy. These should be separate implementations behind one Phoenix sandbox-provider interface; they are not interchangeable drop-ins.

### Filesystem and local tools

`phoenix-file-system`, `phoenix-apply-patch`, `phoenix-ext-multi-env-copy-file`, `phoenix-git-utils`, and `phoenix-tools`, together with already promoted `phoenix-file-search` and `phoenix-file-watcher`.

The file-system and patch crates use Codex protocol, path, and execution abstractions. The multi-environment copy extension depends on the Codex plugin/tool API.

### Plugin lifecycle and skills

`phoenix-plugin`, `phoenix-plugin-host`, `phoenix-core-plugin-common`, `phoenix-core-plugins`, `phoenix-ext-extension-api`, `phoenix-connectors`, `phoenix-ext-connectors`, `phoenix-ext-skills`, `phoenix-skills`, `phoenix-hooks`, and `phoenix-ext-git-attribution`.

Promote these only after matching Phoenix’s existing plugin contract, process isolation, and lifecycle APIs. `phoenix-plugin-host` also uses Codex process and PTY utilities.

### Subagents, collaboration, and task flow

`phoenix-agent-roles`, `phoenix-runtime-agent-instance`, `phoenix-ext-agent`, `phoenix-agent-identity`, `phoenix-ext-agent-message-board`, `phoenix-agent-message-board-client`, `phoenix-message-board`, `phoenix-ext-goal`, `phoenix-ext-queue`, `phoenix-ext-items`, and `phoenix-collaboration-mode-templates` (already outside).

The message board crate directly uses `sqlx` and Codex state. It cannot be promoted under Phoenix’s SurrealDB-primary design without replacing that storage path and migrating its data relationships. The remaining agent extensions depend on Codex core/extension APIs.

### Providers and external integrations

`phoenix-model-provider`, `phoenix-model-provider-info`, `phoenix-models-manager`, `phoenix-ollama`, `phoenix-lmstudio`, `phoenix-chatgpt`, `phoenix-responses-api-proxy`, `phoenix-ext-web-search`, `phoenix-ext-image-generation`, `phoenix-aws-auth`, `phoenix-cloud-client`, `phoenix-cloud-config`, `phoenix-cloud-tasks`, `phoenix-cloud-tasks-client`, `phoenix-login`, and `phoenix-keyring-store`.

The provider adapters are useful as implementation references, but several use Codex core/model/protocol types or Codex-specific login/configuration. Add Phoenix provider traits and configuration before moving them as implementation crates.

### Safety and observability

`phoenix-guardian-context`, `phoenix-ext-guardian-reviewer`, `phoenix-ext-guardian-v2`, `phoenix-ext-guardian-v3`, `phoenix-ext-history-notes`, `phoenix-otel`, `phoenix-analytics`, `phoenix-feedback`, `phoenix-direct-tool-timing`, and `phoenix-otel-trace-websocket`.

These are tied to Codex core, analytics, protocol, or storage context. Extract their policy/data contracts first; do not wire review or telemetry behavior as an authorization boundary.

## Keep in the reference area

- Persistent-store crates and `phoenix-message-board` until their SQLx/state access is replaced with Phoenix SurrealDB repositories.
- `phoenix-app-server-protocol-noop-macros`: no-op derives can silently omit schema/type-generation behavior.
- `phoenix-backend-openapi-models`: generated types for a different backend API.
- `phoenix-agent-telemetry`: Prime Agent-specific event taxonomy and endpoint behavior.
- Full application shells and service daemons (`phoenix-app-server`, `phoenix-cli`, `phoenix-tui`, `phoenix-agent-cli`, `phoenix-agent-terminal-ui`) until their transitive runtime/storage dependencies are mapped.
