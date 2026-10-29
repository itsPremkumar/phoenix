# Phoenix crates

Phoenix-named Rust packages copied into one local workspace for reuse and integration work. The original reference copies remain under `sample all codes/phoenix setup/source-copies/`.

## Crates

| Package | Responsibility | Source |
|---|---|---|
| `phoenix-command-analysis` | Shell text scanning, readable command labels, long-command classification | OpenCrabs utilities |
| `phoenix-sanitization` | Pure text/output redaction helpers | CodeWhale sanitize crate |
| `phoenix-mcp-guidance` | MCP guidance normalization | CodeWhale MCP crate |
| `phoenix-terminal-tool-display` | Tool output display helpers | JCode tool display crate |
| `phoenix-terminal-workspace` | Terminal workspace view helpers | JCode TUI workspace crate |
| `phoenix-usage-types` | Usage-related data types | JCode usage types crate |
| `phoenix-update-core` | Version and update support primitives | JCode update core crate |
| `phoenix-process-hardening` | Process safety and OS hardening helpers | Codex process hardening crate |
| `phoenix-diagnostics` | Host diagnostic primitives | Codex diagnostics crate |
| `phoenix-file-watcher` | Async filesystem change notifications | Codex file watcher crate |
| `phoenix-terminal-detection` | Terminal capability detection | Codex terminal detection crate |
| `phoenix-ansi-escape` | ANSI sequence rendering helpers | Codex ANSI crate |
| `phoenix-async-utils` | Async timing and retry utilities | Codex async utilities crate |
| `phoenix-file-search` | Local file and content search | Codex file search crate |
| `phoenix-collaboration-mode-templates` | Reusable collaboration prompt templates | Codex collaboration templates crate |
| `phoenix-agent-runtime` | Provider-neutral agent loop and cancellation primitives | Prime Agent agent crate |
| `phoenix-experimental-api-macros` | Derive macro for marking experimental API fields and types | Codex experimental API macro crate |
| `phoenix-bwrap` | Bubblewrap launcher and Linux build integration | Codex bwrap crate |
| `phoenix-agent-types` | Agent domain and wire types | Prime Agent shared types crate |
| `phoenix-keyring-store` | OS keyring-backed credential storage | Codex keyring store crate |
| `phoenix-otel-trace-websocket` | WebSocket endpoint for trace export | Codex trace websocket crate |
| `phoenix-tcp-tunnel` | HTTP/3 and QUIC TCP tunnel | Codex TCP tunnel crate |

Each package has a Phoenix-named Cargo manifest and source under its own `src/` directory. The copied Rust implementation is preserved; manifests were rewritten to remove source-workspace inheritance and use explicit dependency versions. Package metadata is local-only (`publish = false`).

## Status

This is a Phoenix-named crate workspace for reuse, not a verified Phoenix production integration. No compilation or tests have been run here. Review each crate’s API, dependency versions, licensing, and frontend/backend integration before adopting it in the Phoenix production workspace. Command analysis is MIT; the Codex-derived crates declare Apache-2.0. The supplied CodeWhale, JCode, and Prime Agent snapshots did not provide clear license metadata; those packages remain unpublished and require provenance/license review before redistribution.

The command-analysis functions inspect command text only; they do not authorize execution or provide a sandbox. MCP guidance normalization is not an MCP transport/server implementation.

The outer workspace currently has 22 package manifests. Three provisional outer source copies are kept under `source-bundles/reference-only/`; their full bundles also remain in `source-bundles/`. Prime Agent telemetry has product-specific event and endpoint behavior; protocol no-op macros intentionally suppress schema/code generation; backend OpenAPI models describe another service's API. They are not included as Phoenix integration packages.

The promoted additions still have practical limits: Bubblewrap is Linux-only, keyring storage uses platform services, trace export needs an authenticated server route, and the TCP tunnel has pinned Git dependencies and needs network security review. None have been compiled or tested.

## Full Codex, JCode, and Prime Agent source bundles

`source-bundles/` contains 134 additional Phoenix-prefixed feature folders from the supplied coding-agent projects. The full folder list is in `source-bundles/PHOENIX_FEATURE_INDEX.md`. The original Rust source is preserved. Where a package manifest existed, its package name was changed to the matching `phoenix-*` name; upstream dependency references remain unchanged.

These source bundles are excluded from the standalone workspace because they still require upstream sibling crates and workspace dependency definitions. Persistent-store and test-support crates were excluded from the Codex source bundles. The copied API, provider, app-server, and agent crates have not had their full transitive dependencies audited. `jcode-tui-messages` was supplied without a `Cargo.toml` and is included as source only. The root workspace packages above are selected low-coupling extractions; the bundles preserve the larger implementations for future dependency mapping.
