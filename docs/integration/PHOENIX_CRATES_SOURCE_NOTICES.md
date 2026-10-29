# Source notices

The Rust source files in these packages are copied from the local sample-project folders. The reference snapshots remain unchanged in `sample all codes/phoenix setup/source-copies/`.

| Phoenix package | Source path under `sample all codes` | Changes made |
|---|---|---|
| `phoenix-command-analysis` | `src/utils/{shell_scan,command_label,long_command}.rs` | The command-analysis source was copied from the already staged standalone crate. Its two module imports were previously adjusted from `crate::utils::shell_scan` to `crate::shell_scan`. |
| `phoenix-sanitization` | `phoenix setup/source-copies/codewhale/crates/sanitize/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-mcp-guidance` | `phoenix setup/source-copies/codewhale/crates/mcp/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-terminal-tool-display` | `phoenix setup/source-copies/jcode/crates/jcode-tui-tool-display/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-terminal-workspace` | `phoenix setup/source-copies/jcode/crates/jcode-tui-workspace/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-usage-types` | `phoenix setup/source-copies/jcode/crates/jcode-usage-types/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-update-core` | `phoenix setup/source-copies/jcode/crates/jcode-update-core/src/` | Rust source copied unchanged; Cargo manifest rewritten with explicit dependencies. |
| `phoenix-process-hardening` | `phoenix setup/source-copies/codex-rs/process-hardening/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-diagnostics` | `phoenix setup/source-copies/codex-rs/diagnostics/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-file-watcher` | `phoenix setup/source-copies/codex-rs/file-watcher/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-terminal-detection` | `phoenix setup/source-copies/codex-rs/terminal-detection/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-ansi-escape` | `phoenix setup/source-copies/codex-rs/ansi-escape/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-async-utils` | `phoenix setup/source-copies/codex-rs/async-utils/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-file-search` | `phoenix setup/source-copies/codex-rs/file-search/src/` | Rust source copied unchanged; Cargo package renamed and manifest dependencies made explicit. |
| `phoenix-collaboration-mode-templates` | `phoenix setup/source-copies/codex-rs/collaboration-mode-templates/src/` | Rust source copied unchanged; Cargo package renamed. |
| `phoenix-agent-runtime` | `phoenix setup/source-copies/prime-agent/crates/pa-agent/src/` | Rust source copied unchanged; manifest rebuilt with explicit external dependencies. |
| `phoenix-experimental-api-macros` | `phoenix setup/source-copies/codex-rs/codex-experimental-api-macros/src/` | Rust source copied unchanged; manifest rebuilt with explicit external dependencies. |
| `phoenix-bwrap` | `phoenix setup/source-copies/codex-rs/bwrap/` | Full crate copied; manifest rebuilt with explicit dependencies. Linux-only. |
| `phoenix-agent-types` | `phoenix setup/source-copies/prime-agent/crates/pa-types/` | Full crate copied; manifest rebuilt with explicit dependencies. |
| `phoenix-keyring-store` | `phoenix setup/source-copies/codex-rs/keyring-store/` | Full crate copied; manifest rebuilt with explicit OS-specific dependencies. |
| `phoenix-otel-trace-websocket` | `phoenix setup/source-copies/codex-rs/otel-trace-websocket/` | Full crate copied; manifest rebuilt with explicit dependencies. |
| `phoenix-tcp-tunnel` | `phoenix setup/source-copies/codex-rs/tcp-tunnel/` | Full crate copied; manifest rebuilt with explicit versions and original pinned H3 revisions. |

OpenCrabs identifies the command-analysis source as MIT; the MIT license text is included in `LICENSE`. Codex workspace package metadata declares Apache-2.0; its license text was not present in the supplied snapshot. The available CodeWhale, JCode, and Prime Agent snapshots do not establish license terms in these copied crate manifests or include their full workspace license metadata. Do not redistribute those derived packages until their applicable licenses are verified.

## Full JCode and Prime Agent bundles

The full crate source trees were copied into `source-bundles/` and given Phoenix-prefixed directory names. Cargo package names were changed to match where a `Cargo.toml` exists; Rust source and dependency declarations were not rewritten.

JCode folders: `phoenix-terminal-ui/`, `phoenix-message-types/`, `phoenix-permission-ui/`, `phoenix-terminal-renderer/`, `phoenix-session-picker/`, `phoenix-terminal-style/`, `phoenix-tool-display/`, `phoenix-usage-overlay/`, `phoenix-visual-debug/`, `phoenix-workspace-view/`, `phoenix-update-engine/`, `phoenix-usage-contracts/`, and `phoenix-voice-input/`.

Prime Agent folders: `phoenix-agent-runtime/`, `phoenix-agent-ai/`, `phoenix-agent-cli/`, `phoenix-agent-core/`, `phoenix-agent-daemon/`, `phoenix-model-catalog/`, `phoenix-agent-performance/`, `phoenix-agent-telemetry/`, `phoenix-agent-terminal-ui/`, and `phoenix-agent-types/`.

These source bundles are not workspace members and are not ready-to-build Phoenix crates: workspace-inherited dependency declarations and upstream sibling-crate references remain. JCode and Prime Agent license metadata was not present in the supplied project roots, so verify rights before redistribution. No compilation was run.

## Additional Codex-derived bundles

Another 111 complete Cargo crate folders from the supplied Codex tree were copied under `source-bundles/` using Phoenix feature names, with matching Cargo package names. The exact folder list is in `source-bundles/PHOENIX_FEATURE_INDEX.md`. Rust implementation files and upstream dependency declarations were preserved. The already curated root packages may have a separate direct Phoenix copy; these source bundles retain complete source folders.

Explicit storage/history crates (`agent-graph-store`, `attachment-store`, `history`, `message-history`, `memories`, `rollout`, `rollout-trace`, `state`, `thread-store`) and test/support-only folders were excluded. The other bundles still depend on the Codex workspace, and some application/API crates may depend indirectly on persistence or platform services; no transitive audit, build, or test was performed. Codex package metadata declares Apache-2.0; the supplied Codex tree did not include the license text.

Three provisional outer source copies are retained under `source-bundles/reference-only/` while their full bundles remain at the top level: `phoenix-agent-telemetry/` (product-specific event taxonomy and endpoint), `phoenix-app-server-protocol-noop-macros/` (intentionally no-op derives), and `phoenix-backend-openapi-models/` (generated types for a different service API). They were not added to the Phoenix workspace.
