# Phoenix production baseline: source inventory

Commit: 0cf4cb17ab592f9f19f9e917aa937f54b1b94fb7

**Not production-ready.** This is a read-only source inventory, not proof of build, runtime activation, correct persistence, or end-to-end behavior.

Source declaration counts include tests/reference code and cannot be treated as feature or active-plugin counts.

## Summary

- workspace_packages: 138
- source_packages: 143
- outside_workspace_packages: 5
- rust_files_inspected: 2518
- rust_test_declaration_candidates: 8093
- plugin_declaration_candidates: 32
- literal_route_candidates: 1283
- public_interface_candidates: 280
- frontend_test_files: 186
- frontend_tests_outside_default_glob: 3
- skipped_paths: 0
- production_ready: false

## Package/capability ownership matrix

Classification is a navigation/review aid, not proof that a package is one plugin. Every runtime binding remains unverified.

| Source owner | Classification | Workspace | Rust files | Test candidates | Plugin candidates | Manifest |
|---|---|---|---:|---:|---:|---|
| extract_cfg_tests | outside workspace: review required | no | 1 | 0 | 0 | crates/extract_cfg_tests/Cargo.toml |
| phoenix-a2a | tools/integrations capability or support | yes | 1 | 13 | 0 | crates/phoenix-a2a/Cargo.toml |
| phoenix-acp-macros | tools/integrations capability or support | yes | 1 | 0 | 0 | crates/phoenix-acp-macros/Cargo.toml |
| phoenix-acp | tools/integrations capability or support | yes | 6 | 24 | 0 | crates/phoenix-acp/Cargo.toml |
| phoenix-agent-ai | agent/model capability or support | yes | 86 | 378 | 0 | crates/phoenix-agent-ai/Cargo.toml |
| phoenix-agent-engine | agent/model capability or support | yes | 10 | 29 | 0 | crates/phoenix-agent-engine/Cargo.toml |
| phoenix-agent-graph-store | agent/model capability or support | yes | 6 | 9 | 0 | crates/phoenix-agent-graph-store/Cargo.toml |
| phoenix-agent-runtime | agent/model capability or support | yes | 14 | 12 | 0 | crates/phoenix-agent-runtime/Cargo.toml |
| phoenix-agent-sdk | agent/model capability or support | yes | 4 | 39 | 0 | crates/phoenix-agent-sdk/Cargo.toml |
| phoenix-agent-telemetry | agent/model capability or support | yes | 18 | 68 | 0 | crates/phoenix-agent-telemetry/Cargo.toml |
| phoenix-agent-terminal-ui | agent/model capability or support | yes | 308 | 1723 | 0 | crates/phoenix-agent-terminal-ui/Cargo.toml |
| phoenix-agent-types | agent/model capability or support | yes | 41 | 140 | 0 | crates/phoenix-agent-types/Cargo.toml |
| phoenix-agent | agent/model capability or support | yes | 29 | 271 | 3 | crates/phoenix-agent/Cargo.toml |
| phoenix-ansi-escape | UI/operations capability or support | yes | 1 | 0 | 0 | crates/phoenix-ansi-escape/Cargo.toml |
| phoenix-api | configuration/composition/transport | yes | 127 | 190 | 1 | crates/phoenix-api/Cargo.toml |
| phoenix-apply-patch | tools/integrations capability or support | yes | 5 | 48 | 0 | crates/phoenix-apply-patch/Cargo.toml |
| phoenix-arch-tests | support library: review required | yes | 8 | 18 | 0 | crates/phoenix-arch-tests/Cargo.toml |
| phoenix-async-utils | support library: review required | yes | 2 | 3 | 0 | crates/phoenix-async-utils/Cargo.toml |
| phoenix-attachment-store | support library: review required | yes | 3 | 7 | 0 | crates/phoenix-attachment-store/Cargo.toml |
| phoenix-automations | execution/orchestration capability or support | yes | 7 | 59 | 0 | crates/phoenix-automations/Cargo.toml |
| phoenix-brain-agent | outside workspace: review required | no | 378 | 55 | 0 | crates/phoenix-brain-agent/Cargo.toml |
| phoenix-brain | agent/model capability or support | yes | 3 | 20 | 0 | crates/phoenix-brain/Cargo.toml |
| phoenix-browser | tools/integrations capability or support | yes | 4 | 19 | 0 | crates/phoenix-browser/Cargo.toml |
| phoenix-build-info | support library: review required | yes | 3 | 8 | 0 | crates/phoenix-build-info/Cargo.toml |
| phoenix-bwrap | support library: review required | yes | 2 | 0 | 0 | crates/phoenix-bwrap/Cargo.toml |
| phoenix-channels | tools/integrations capability or support | yes | 7 | 31 | 0 | crates/phoenix-channels/Cargo.toml |
| phoenix-checkpoint | execution/orchestration capability or support | yes | 1 | 4 | 0 | crates/phoenix-checkpoint/Cargo.toml |
| phoenix-cli | configuration/composition/transport | yes | 63 | 99 | 8 | crates/phoenix-cli/Cargo.toml |
| phoenix-code-mode | support library: review required | yes | 4 | 23 | 0 | crates/phoenix-code-mode/Cargo.toml |
| phoenix-codegraph | memory/knowledge capability or support | yes | 1 | 12 | 0 | crates/phoenix-codegraph/Cargo.toml |
| phoenix-cognition | memory/knowledge capability or support | yes | 30 | 103 | 1 | crates/phoenix-cognition/Cargo.toml |
| phoenix-collaboration-mode-templates | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-collaboration-mode-templates/Cargo.toml |
| phoenix-command-analysis | support library: review required | yes | 4 | 0 | 0 | crates/phoenix-command-analysis/Cargo.toml |
| phoenix-config | configuration/composition/transport | yes | 4 | 78 | 0 | crates/phoenix-config/Cargo.toml |
| phoenix-context-management | agent/model capability or support | yes | 7 | 13 | 0 | crates/phoenix-context-management/Cargo.toml |
| phoenix-contracts | foundations/mandatory guards | yes | 6 | 28 | 0 | crates/phoenix-contracts/Cargo.toml |
| phoenix-core-plugin-common | plugin contracts/host | yes | 5 | 4 | 0 | crates/phoenix-core-plugin-common/Cargo.toml |
| phoenix-core | foundations/mandatory guards | yes | 17 | 88 | 0 | crates/phoenix-core/Cargo.toml |
| phoenix-cron | execution/orchestration capability or support | yes | 1 | 19 | 0 | crates/phoenix-cron/Cargo.toml |
| phoenix-decisions | memory/knowledge capability or support | yes | 1 | 12 | 0 | crates/phoenix-decisions/Cargo.toml |
| phoenix-diagnostics | UI/operations capability or support | yes | 1 | 0 | 0 | crates/phoenix-diagnostics/Cargo.toml |
| phoenix-direct-tool-timing | support library: review required | yes | 5 | 8 | 0 | crates/phoenix-direct-tool-timing/Cargo.toml |
| phoenix-documents | tools/integrations capability or support | yes | 3 | 13 | 0 | crates/phoenix-documents/Cargo.toml |
| phoenix-download-manager | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-download-manager/Cargo.toml |
| phoenix-durable-agent | execution/orchestration capability or support | yes | 6 | 0 | 0 | crates/phoenix-durable-agent/Cargo.toml |
| phoenix-durable-api | execution/orchestration capability or support | yes | 2 | 0 | 0 | crates/phoenix-durable-api/Cargo.toml |
| phoenix-durable-core | execution/orchestration capability or support | yes | 16 | 0 | 0 | crates/phoenix-durable-core/Cargo.toml |
| phoenix-durable-env | execution/orchestration capability or support | yes | 2 | 0 | 0 | crates/phoenix-durable-env/Cargo.toml |
| phoenix-durable-ext | execution/orchestration capability or support | yes | 2 | 0 | 0 | crates/phoenix-durable-ext/Cargo.toml |
| phoenix-durable-plugin | execution/orchestration capability or support | yes | 2 | 0 | 1 | crates/phoenix-durable-plugin/Cargo.toml |
| phoenix-durable-storage | execution/orchestration capability or support | yes | 3 | 0 | 0 | crates/phoenix-durable-storage/Cargo.toml |
| phoenix-environments | tools/integrations capability or support | yes | 1 | 20 | 0 | crates/phoenix-environments/Cargo.toml |
| phoenix-epistemic | memory/knowledge capability or support | yes | 1 | 14 | 0 | crates/phoenix-epistemic/Cargo.toml |
| phoenix-evals | execution/orchestration capability or support | yes | 9 | 52 | 0 | crates/phoenix-evals/Cargo.toml |
| phoenix-events | support library: review required | yes | 5 | 21 | 0 | crates/phoenix-events/Cargo.toml |
| phoenix-evolution | execution/orchestration capability or support | yes | 22 | 127 | 0 | crates/phoenix-evolution/Cargo.toml |
| phoenix-execpolicy | tools/integrations capability or support | yes | 9 | 49 | 0 | crates/phoenix-execpolicy/Cargo.toml |
| phoenix-experimental-api-macros | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-experimental-api-macros/Cargo.toml |
| phoenix-extensions | tools/integrations capability or support | yes | 4 | 18 | 0 | crates/phoenix-extensions/Cargo.toml |
| phoenix-file-search | support library: review required | yes | 4 | 0 | 0 | crates/phoenix-file-search/Cargo.toml |
| phoenix-file-watcher | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-file-watcher/Cargo.toml |
| phoenix-gateway | configuration/composition/transport | yes | 3 | 16 | 0 | crates/phoenix-gateway/Cargo.toml |
| phoenix-graphrag | memory/knowledge capability or support | yes | 13 | 29 | 1 | crates/phoenix-graphrag/Cargo.toml |
| phoenix-harness | execution/orchestration capability or support | yes | 24 | 89 | 0 | crates/phoenix-harness/Cargo.toml |
| phoenix-hooks | tools/integrations capability or support | yes | 1 | 8 | 0 | crates/phoenix-hooks/Cargo.toml |
| phoenix-http-client | support library: review required | yes | 46 | 120 | 0 | crates/phoenix-http-client/Cargo.toml |
| phoenix-identity | foundations/mandatory guards | yes | 5 | 26 | 0 | crates/phoenix-identity/Cargo.toml |
| phoenix-install-context | support library: review required | yes | 3 | 17 | 0 | crates/phoenix-install-context/Cargo.toml |
| phoenix-json-repair | support library: review required | yes | 4 | 47 | 0 | crates/phoenix-json-repair/Cargo.toml |
| phoenix-keyring-store | support library: review required | yes | 2 | 0 | 0 | crates/phoenix-keyring-store/Cargo.toml |
| phoenix-lane | support library: review required | yes | 6 | 74 | 0 | crates/phoenix-lane/Cargo.toml |
| phoenix-learning | execution/orchestration capability or support | yes | 7 | 48 | 0 | crates/phoenix-learning/Cargo.toml |
| phoenix-letta | memory/knowledge capability or support | yes | 18 | 72 | 1 | crates/phoenix-letta/Cargo.toml |
| phoenix-localization | UI/operations capability or support | yes | 3 | 54 | 0 | crates/phoenix-localization/Cargo.toml |
| phoenix-mcp-guidance | tools/integrations capability or support | yes | 1 | 2 | 0 | crates/phoenix-mcp-guidance/Cargo.toml |
| phoenix-mcp-servers | tools/integrations capability or support | yes | 11 | 85 | 0 | crates/phoenix-mcp-servers/Cargo.toml |
| phoenix-mcp | tools/integrations capability or support | yes | 5 | 13 | 0 | crates/phoenix-mcp/Cargo.toml |
| phoenix-memory-system | outside workspace: review required | no | 222 | 0 | 0 | crates/phoenix-memory/advanced-source/Cargo.toml |
| phoenix-memory | memory/knowledge capability or support | yes | 20 | 13 | 1 | crates/phoenix-memory/Cargo.toml |
| phoenix-message-history | agent/model capability or support | yes | 5 | 12 | 0 | crates/phoenix-message-history/Cargo.toml |
| phoenix-message-types | agent/model capability or support | yes | 2 | 0 | 0 | crates/phoenix-message-types/Cargo.toml |
| phoenix-model-catalog | agent/model capability or support | yes | 18 | 76 | 0 | crates/phoenix-model-catalog/Cargo.toml |
| phoenix-models | agent/model capability or support | yes | 24 | 102 | 0 | crates/phoenix-models/Cargo.toml |
| phoenix-notify | UI/operations capability or support | yes | 8 | 42 | 0 | crates/phoenix-notify/Cargo.toml |
| phoenix-observability | UI/operations capability or support | yes | 4 | 15 | 0 | crates/phoenix-observability/Cargo.toml |
| phoenix-office | tools/integrations capability or support | yes | 6 | 29 | 0 | crates/phoenix-office/Cargo.toml |
| phoenix-orchestrator | execution/orchestration capability or support | yes | 32 | 176 | 0 | crates/phoenix-orchestrator/Cargo.toml |
| phoenix-otel-trace-websocket | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-otel-trace-websocket/Cargo.toml |
| phoenix-palette | UI/operations capability or support | yes | 14 | 84 | 0 | crates/phoenix-palette/Cargo.toml |
| phoenix-pipeline | support library: review required | yes | 4 | 17 | 0 | crates/phoenix-pipeline/Cargo.toml |
| phoenix-plugin-sdk | plugin contracts/host | yes | 8 | 11 | 1 | crates/phoenix-plugin-sdk/Cargo.toml |
| phoenix-plugins | plugin contracts/host | yes | 15 | 132 | 5 | crates/phoenix-plugins/Cargo.toml |
| phoenix-proactive | outside workspace: review required | no | 8 | 30 | 0 | crates/phoenix-proactive/Cargo.toml |
| phoenix-process-hardening | support library: review required | yes | 1 | 2 | 0 | crates/phoenix-process-hardening/Cargo.toml |
| phoenix-provider-types | agent/model capability or support | yes | 37 | 625 | 0 | crates/phoenix-provider-types/Cargo.toml |
| phoenix-providers | agent/model capability or support | yes | 29 | 288 | 0 | crates/phoenix-providers/Cargo.toml |
| phoenix-python | tools/integrations capability or support | yes | 1 | 0 | 0 | crates/phoenix-python/Cargo.toml |
| phoenix-rag | memory/knowledge capability or support | yes | 5 | 5 | 0 | crates/phoenix-rag/Cargo.toml |
| swiftide-core | vendored library | yes | 36 | 86 | 0 | crates/phoenix-rag/vendor/swiftide-core/Cargo.toml |
| swiftide-indexing | vendored library | yes | 15 | 45 | 0 | crates/phoenix-rag/vendor/swiftide-indexing/Cargo.toml |
| phoenix-recipes | execution/orchestration capability or support | yes | 8 | 75 | 0 | crates/phoenix-recipes/Cargo.toml |
| phoenix-research | execution/orchestration capability or support | yes | 2 | 11 | 0 | crates/phoenix-research/Cargo.toml |
| phoenix-rig-agent | agent/model capability or support | yes | 5 | 4 | 0 | crates/phoenix-rig-agent/Cargo.toml |
| phoenix-roaming | support library: review required | yes | 11 | 29 | 0 | crates/phoenix-roaming/Cargo.toml |
| phoenix-runtime | support library: review required | yes | 4 | 39 | 0 | crates/phoenix-runtime/Cargo.toml |
| phoenix-sandbox | tools/integrations capability or support | yes | 14 | 40 | 0 | crates/phoenix-sandbox/Cargo.toml |
| phoenix-sanitization | support library: review required | yes | 3 | 11 | 0 | crates/phoenix-sanitization/Cargo.toml |
| phoenix-scheduler | execution/orchestration capability or support | yes | 2 | 24 | 0 | crates/phoenix-scheduler/Cargo.toml |
| phoenix-sdk-types | agent/model capability or support | yes | 5 | 5 | 0 | crates/phoenix-sdk-types/Cargo.toml |
| phoenix-secrets | foundations/mandatory guards | yes | 3 | 15 | 0 | crates/phoenix-secrets/Cargo.toml |
| phoenix-security | foundations/mandatory guards | yes | 11 | 78 | 0 | crates/phoenix-security/Cargo.toml |
| phoenix-skill-evolution | tools/integrations capability or support | yes | 6 | 2 | 0 | crates/phoenix-skill-evolution/Cargo.toml |
| phoenix-skills | tools/integrations capability or support | yes | 6 | 43 | 0 | crates/phoenix-skills/Cargo.toml |
| phoenix-storage-surrealdb | primary persistence | yes | 195 | 65 | 1 | crates/phoenix-storage-surrealdb/Cargo.toml |
| phoenix-subagents | execution/orchestration capability or support | yes | 23 | 126 | 1 | crates/phoenix-subagents/Cargo.toml |
| phoenix-supervisor | UI/operations capability or support | yes | 11 | 10 | 0 | crates/phoenix-supervisor/Cargo.toml |
| phoenix-swarm | execution/orchestration capability or support | yes | 35 | 13 | 1 | crates/phoenix-swarm/Cargo.toml |
| phoenix-swarms | execution/orchestration capability or support | yes | 42 | 63 | 0 | crates/phoenix-swarms/Cargo.toml |
| phoenix-tcp-tunnel | support library: review required | yes | 3 | 0 | 0 | crates/phoenix-tcp-tunnel/Cargo.toml |
| phoenix-terminal-detection | UI/operations capability or support | yes | 1 | 0 | 0 | crates/phoenix-terminal-detection/Cargo.toml |
| phoenix-terminal-tool-display | UI/operations capability or support | yes | 1 | 9 | 0 | crates/phoenix-terminal-tool-display/Cargo.toml |
| phoenix-terminal-workspace | UI/operations capability or support | yes | 4 | 24 | 0 | crates/phoenix-terminal-workspace/Cargo.toml |
| phoenix-tools | tools/integrations capability or support | yes | 45 | 306 | 6 | crates/phoenix-tools/Cargo.toml |
| phoenix-trust | foundations/mandatory guards | yes | 9 | 63 | 0 | crates/phoenix-trust/Cargo.toml |
| phoenix-tui-permissions | UI/operations capability or support | yes | 1 | 0 | 0 | crates/phoenix-tui-permissions/Cargo.toml |
| phoenix-tui-render | UI/operations capability or support | yes | 10 | 71 | 0 | crates/phoenix-tui-render/Cargo.toml |
| phoenix-tui-session-picker | UI/operations capability or support | yes | 1 | 2 | 0 | crates/phoenix-tui-session-picker/Cargo.toml |
| phoenix-tui-style | UI/operations capability or support | yes | 11 | 84 | 0 | crates/phoenix-tui-style/Cargo.toml |
| phoenix-tui-usage-overlay | UI/operations capability or support | yes | 1 | 4 | 0 | crates/phoenix-tui-usage-overlay/Cargo.toml |
| phoenix-tui-visual-debug | UI/operations capability or support | yes | 1 | 0 | 0 | crates/phoenix-tui-visual-debug/Cargo.toml |
| phoenix-unified-exec | tools/integrations capability or support | yes | 3 | 21 | 0 | crates/phoenix-unified-exec/Cargo.toml |
| phoenix-update-core | support library: review required | yes | 1 | 16 | 0 | crates/phoenix-update-core/Cargo.toml |
| phoenix-usage-types | support library: review required | yes | 1 | 11 | 0 | crates/phoenix-usage-types/Cargo.toml |
| phoenix-utils-absolute-path | support library: review required | yes | 4 | 35 | 0 | crates/phoenix-utils-absolute-path/Cargo.toml |
| phoenix-utils-critical-path | support library: review required | yes | 2 | 10 | 0 | crates/phoenix-utils-critical-path/Cargo.toml |
| phoenix-utils-home-dir | support library: review required | yes | 1 | 4 | 0 | crates/phoenix-utils-home-dir/Cargo.toml |
| phoenix-utils-rustls-provider | support library: review required | yes | 1 | 0 | 0 | crates/phoenix-utils-rustls-provider/Cargo.toml |
| phoenix-vitals | UI/operations capability or support | yes | 1 | 5 | 0 | crates/phoenix-vitals/Cargo.toml |
| phoenix-voice | tools/integrations capability or support | yes | 1 | 5 | 0 | crates/phoenix-voice/Cargo.toml |
| phoenix-web | tools/integrations capability or support | yes | 16 | 62 | 0 | crates/phoenix-web/Cargo.toml |
| phoenix-workflow-js | execution/orchestration capability or support | yes | 6 | 12 | 0 | crates/phoenix-workflow-js/Cargo.toml |
| phoenix-workflow | execution/orchestration capability or support | yes | 15 | 237 | 0 | crates/phoenix-workflow/Cargo.toml |
| phoenix-legacy-import | outside workspace: review required | no | 5 | 0 | 0 | tools/phoenix-legacy-import/Cargo.toml |

## Plugin declarations — runtime state unverified

| ID candidate | Source owner | Evidence |
|---|---|---|
| phoenix.bots.mode_registry | phoenix-agent | crates/phoenix-agent/src/bot_modes.rs:239 |
| phoenix.subagents.provider_registry | phoenix-agent | crates/phoenix-agent/src/delegation.rs:1425 |
| phoenix.agent.middleware.registry | phoenix-agent | crates/phoenix-agent/src/middleware.rs:85 |
| phoenix.test.plugin | phoenix-api | crates/phoenix-api/src/lib.rs:7515 |
| phoenix.memory.surreal_store | phoenix-cli | crates/phoenix-cli/src/memory.rs:33 |
| phoenix.bots.directory | phoenix-cli | crates/phoenix-cli/src/serve.rs:160 |
| phoenix.experts.panel | phoenix-cli | crates/phoenix-cli/src/serve.rs:180 |
| phoenix.orchestration.scheduler | phoenix-cli | crates/phoenix-cli/src/setup.rs:711 |
| phoenix.experts.panel | phoenix-cli | crates/phoenix-cli/src/setup.rs:758 |
| phoenix.subagents.provider_registry | phoenix-cli | crates/phoenix-cli/src/setup.rs:772 |
| phoenix.subagents.extension_registry | phoenix-cli | crates/phoenix-cli/src/setup.rs:790 |
| phoenix.bots.mode_registry | phoenix-cli | crates/phoenix-cli/src/setup.rs:804 |
| phoenix.memory.cognition | phoenix-cognition | crates/phoenix-cognition/src/plugins/plugin.rs:31 |
| phoenix.durable | phoenix-durable-plugin | crates/phoenix-durable-plugin/src/plugin.rs:108 |
| phoenix.knowledge.graph | phoenix-graphrag | crates/phoenix-graphrag/src/plugin.rs:19 |
| phoenix.memory.stateful_agent | phoenix-letta | crates/phoenix-letta/src/plugin.rs:20 |
| phoenix.memory.core | phoenix-memory | crates/phoenix-memory/src/plugins/plugin.rs:286 |
| phoenix.tools.demo | phoenix-plugin-sdk | crates/phoenix-plugin-sdk/src/manifest.rs:135 |
| phoenix.models.openai | phoenix-plugins | crates/phoenix-plugins/src/lib.rs:888 |
| phoenix.test.settings | phoenix-plugins | crates/phoenix-plugins/src/lib.rs:964 |
| phoenix.test.memory | phoenix-plugins | crates/phoenix-plugins/src/lib.rs:1148 |
| phoenix.test.stuck_health | phoenix-plugins | crates/phoenix-plugins/src/lib.rs:1193 |
| phoenix.test.panicking_health | phoenix-plugins | crates/phoenix-plugins/src/lib.rs:1232 |
| phoenix.observability.audit | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/support/audit_recorder.rs:21 |
| phoenix.subagents.storage.surreal | phoenix-subagents | crates/phoenix-subagents/src/plugin.rs:197 |
| phoenix.swarm.core | phoenix-swarm | crates/phoenix-swarm/src/plugin.rs:104 |
| phoenix.tools.automations | phoenix-tools | crates/phoenix-tools/src/automations.rs:27 |
| phoenix.kanban | phoenix-tools | crates/phoenix-tools/src/kanban.rs:108 |
| phoenix.tools.filesystem | phoenix-tools | crates/phoenix-tools/src/lib.rs:7129 |
| phoenix.tools.skills | phoenix-tools | crates/phoenix-tools/src/lib.rs:7397 |
| phoenix.workforce.messaging | phoenix-tools | crates/phoenix-tools/src/lib.rs:7529 |
| phoenix.workforce.inbox | phoenix-tools | crates/phoenix-tools/src/lib.rs:7625 |

## Literal API/transport routes — mounting and auth unverified

Dynamic routes, nest prefixes, generated routes, and compiled feature selection require separate verification.

| Path candidate | Method candidates | Source owner | Evidence |
|---|---|---|---|
| /api/live | get | phoenix-api | crates/phoenix-api/src/frontend.rs:80 |
| /api/memory | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1040 |
| /api/memory/{memory_id} | delete | phoenix-api | crates/phoenix-api/src/lib.rs:1041 |
| /api/health | get | phoenix-api | crates/phoenix-api/src/lib.rs:1057 |
| /health | get | phoenix-api | crates/phoenix-api/src/lib.rs:1059 |
| /api/providers/diagnostics | get | phoenix-api | crates/phoenix-api/src/lib.rs:1060 |
| /api/live | get | phoenix-api | crates/phoenix-api/src/lib.rs:1061 |
| /api/ready | get | phoenix-api | crates/phoenix-api/src/lib.rs:1062 |
| /health/ready | get | phoenix-api | crates/phoenix-api/src/lib.rs:1063 |
| /api/vitals | get | phoenix-api | crates/phoenix-api/src/lib.rs:1064 |
| /api/models | get | phoenix-api | crates/phoenix-api/src/lib.rs:1065 |
| /api/models/{model_id} | get | phoenix-api | crates/phoenix-api/src/lib.rs:1066 |
| /api/tools | get | phoenix-api | crates/phoenix-api/src/lib.rs:1067 |
| /api/tools/visible | get | phoenix-api | crates/phoenix-api/src/lib.rs:1068 |
| /api/toolsets | get | phoenix-api | crates/phoenix-api/src/lib.rs:1069 |
| /api/learning/graph | get | phoenix-api | crates/phoenix-api/src/lib.rs:1070 |
| /api/sessions/search | get | phoenix-api | crates/phoenix-api/src/lib.rs:1071 |
| /api/diagnostics/evals | get | phoenix-api | crates/phoenix-api/src/lib.rs:1072 |
| /api/scheduled-jobs | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1073 |
| /api/threads/{id}/goals | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1074 |
| /api/agents | get | phoenix-api | crates/phoenix-api/src/lib.rs:1078 |
| /api/plugins | get | phoenix-api | crates/phoenix-api/src/lib.rs:1079 |
| /api/runs | get | phoenix-api | crates/phoenix-api/src/lib.rs:1080 |
| /api/runs/recovery | get | phoenix-api | crates/phoenix-api/src/lib.rs:1081 |
| /api/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/lib.rs:1082 |
| /api/runs/{run_id}/messages | get | phoenix-api | crates/phoenix-api/src/lib.rs:1083 |
| /api/runs/{run_id}/children | get | phoenix-api | crates/phoenix-api/src/lib.rs:1084 |
| /api/runs/{run_id}/cancel | post | phoenix-api | crates/phoenix-api/src/lib.rs:1085 |
| /api/threads/{thread_id}/runs/{run_id}/cancel | post | phoenix-api | crates/phoenix-api/src/lib.rs:1086 |
| /api/threads/{thread_id}/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/lib.rs:1090 |
| /api/threads/{thread_id}/runs/{run_id}/stream | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1094 |
| /api/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/lib.rs:1098 |
| /api/runs/{run_id}/events | get | phoenix-api | crates/phoenix-api/src/lib.rs:1102 |
| /api/runs/{run_id}/events/stream | get | phoenix-api | crates/phoenix-api/src/lib.rs:1103 |
| /api/approvals | get | phoenix-api | crates/phoenix-api/src/lib.rs:1104 |
| /api/approvals/review | get | phoenix-api | crates/phoenix-api/src/lib.rs:1105 |
| /api/approvals/{approval_id}/decision | post | phoenix-api | crates/phoenix-api/src/lib.rs:1106 |
| /api/approvals/{approval_id}/resume | post | phoenix-api | crates/phoenix-api/src/lib.rs:1110 |
| /api/usage | get | phoenix-api | crates/phoenix-api/src/lib.rs:1114 |
| /api/routing/decisions | get | phoenix-api | crates/phoenix-api/src/lib.rs:1115 |
| /api/runs/{run_id}/tools | get | phoenix-api | crates/phoenix-api/src/lib.rs:1116 |
| /api/runs/{run_id}/tools/{call_id}/reconciliations | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1117 |
| /api/goals | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1121 |
| /api/goals/{goal_id} | get, patch | phoenix-api | crates/phoenix-api/src/lib.rs:1122 |
| /api/goals/{goal_id}/tasks | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1126 |
| /api/goals/{goal_id}/plan | post | phoenix-api | crates/phoenix-api/src/lib.rs:1130 |
| /api/goals/{goal_id}/plan/flow | post | phoenix-api | crates/phoenix-api/src/lib.rs:1134 |
| /api/goals/{goal_id}/plan/hierarchical | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1138 |
| /api/goals/{goal_id}/plan/analysis | get | phoenix-api | crates/phoenix-api/src/lib.rs:1142 |
| /api/goals/{goal_id}/plan/generate | post | phoenix-api | crates/phoenix-api/src/lib.rs:1146 |
| /api/goals/{goal_id}/projection | get | phoenix-api | crates/phoenix-api/src/lib.rs:1150 |
| /api/goals/{goal_id}/tasks/{task_id}/state | patch | phoenix-api | crates/phoenix-api/src/lib.rs:1151 |
| /api/goals/{goal_id}/tasks/{task_id}/cancel | post | phoenix-api | crates/phoenix-api/src/lib.rs:1155 |
| /api/goals/{goal_id}/tasks/{task_id}/resolve | post | phoenix-api | crates/phoenix-api/src/lib.rs:1159 |
| /api/goals/{goal_id}/tasks/{task_id}/dependencies | get, put | phoenix-api | crates/phoenix-api/src/lib.rs:1163 |
| /api/goals/{goal_id}/tasks/{task_id}/events | get | phoenix-api | crates/phoenix-api/src/lib.rs:1167 |
| /api/tasks | get | phoenix-api | crates/phoenix-api/src/lib.rs:1171 |
| /api/workers/claim | post | phoenix-api | crates/phoenix-api/src/lib.rs:1172 |
| /api/workers/leases/{task_id}/renew | post | phoenix-api | crates/phoenix-api/src/lib.rs:1173 |
| /api/workers/leases/{task_id}/complete | post | phoenix-api | crates/phoenix-api/src/lib.rs:1177 |
| /api/workers/leases/{task_id}/fail | post | phoenix-api | crates/phoenix-api/src/lib.rs:1181 |
| /api/workers/leases/{task_id}/cancellation | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1185 |
| /api/workers/recover-expired | post | phoenix-api | crates/phoenix-api/src/lib.rs:1189 |
| /api/threads | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1193 |
| /api/threads/{thread_id}/messages | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1194 |
| /api/threads/{thread_id}/runs | get, post | phoenix-api | crates/phoenix-api/src/lib.rs:1198 |
| /api/threads/{thread_id}/runs/wait | post | phoenix-api | crates/phoenix-api/src/lib.rs:1202 |
| /api/threads/{thread_id}/runs/stream | post | phoenix-api | crates/phoenix-api/src/lib.rs:1206 |
| / | get | phoenix-api | crates/phoenix-api/src/lib.rs:1329 |
| /api/protocols/a2a/cards | get, post | phoenix-api | crates/phoenix-api/src/routes/a2a.rs:25 |
| /api/protocols/a2a/cards/{agent_id} | get | phoenix-api | crates/phoenix-api/src/routes/a2a.rs:29 |
| /api/protocols/a2a/delegate | post | phoenix-api | crates/phoenix-api/src/routes/a2a.rs:30 |
| /api/protocols/a2a/tasks | post | phoenix-api | crates/phoenix-api/src/routes/a2a.rs:31 |
| /api/adaptive/proposals | post | phoenix-api | crates/phoenix-api/src/routes/adaptive.rs:24 |
| /api/adaptive/contrast | post | phoenix-api | crates/phoenix-api/src/routes/adaptive.rs:25 |
| /api/adaptive/transfer | post | phoenix-api | crates/phoenix-api/src/routes/adaptive.rs:26 |
| /api/adaptive/parallel | post | phoenix-api | crates/phoenix-api/src/routes/adaptive.rs:27 |
| /api/memory/types | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:28 |
| /api/memory/overview | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:29 |
| /api/memory/records | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:30 |
| /api/memory/records/{record_id} | delete, get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:31 |
| /api/memory/records/{record_id}/invalidate | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:35 |
| /api/memory/recall | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:39 |
| /api/memory/preferences | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:40 |
| /api/memory/preferences/{preference_id} | delete | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:44 |
| /api/memory/relations/{record_id} | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:48 |
| /api/memory/relations | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:49 |
| /api/memory/summaries | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:50 |
| /api/memory/conflicts | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:51 |
| /api/memory/conflicts/{conflict_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:52 |
| /api/memory/consolidate | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:56 |
| /api/memory/benchmark | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:57 |
| /api/memory/backup | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:58 |
| /api/memory/restore | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:59 |
| /api/memory/records/{record_id}/reinforce | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:60 |
| /api/memory/records/{record_id}/outcome | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:64 |
| /api/memory/summarize | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:68 |
| /api/memory/decay | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:69 |
| /api/memory/health | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:70 |
| /api/memory/consolidation/proposals | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:71 |
| /api/memory/consolidation/proposals/{proposal_id} | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:75 |
| /api/memory/dream | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:79 |
| /api/memory/consensus | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:80 |
| /api/memory/beliefs | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:84 |
| /api/memory/beliefs/{belief_id} | delete | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:85 |
| /api/memory/experiences | get, post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:89 |
| /api/memory/experiences/{experience_id}/outcome | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:93 |
| /api/memory/consequence | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:97 |
| /api/memory/failures | get | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:98 |
| /api/memory/ground | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:99 |
| /api/memory/repair | post | phoenix-api | crates/phoenix-api/src/routes/agent_memory.rs:100 |
| /api/apex/status | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:65 |
| /api/apex/policy | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:66 |
| /api/apex/estop | delete, post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:67 |
| /api/apex/cycle | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:68 |
| /api/apex/contract | put | phoenix-api | crates/phoenix-api/src/routes/apex.rs:69 |
| /api/apex/locks | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:70 |
| /api/apex/locks/{name} | delete | phoenix-api | crates/phoenix-api/src/routes/apex.rs:71 |
| /api/apex/strategy | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:72 |
| /api/apex/agents/spawn | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:73 |
| /api/apex/sessions | get, post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:74 |
| /api/apex/sessions/{session_id} | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:78 |
| /api/apex/{session_id} | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:81 |
| /api/apex/sessions/{session_id}/dispatch | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:82 |
| /api/apex/sessions/{session_id}/cycle | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:83 |
| /api/apex/executive/sweep | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:84 |
| /api/apex/sessions/{session_id}/steer | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:85 |
| /api/apex/sessions/{session_id}/replan | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:86 |
| /api/apex/sessions/{session_id}/acceptance | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:87 |
| /api/apex/pause | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:88 |
| /api/apex/resume | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:89 |
| /api/apex/stop | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:90 |
| /api/apex/mode | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:91 |
| /api/apex/enable | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:92 |
| /api/apex/disable | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:93 |
| /api/apex/invariants | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:94 |
| /api/apex/goals | get, post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:95 |
| /api/apex/goals/{goal_id} | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:96 |
| /api/apex/goals/{goal_id}/steer | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:97 |
| /api/apex/goals/{goal_id}/replan | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:98 |
| /api/apex/goals/{goal_id}/verify | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:99 |
| /api/apex/goals/{goal_id}/tasks | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:100 |
| /api/apex/goals/{goal_id}/agents | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:101 |
| /api/apex/goals/{goal_id}/workflow | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:102 |
| /api/apex/goals/{goal_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:103 |
| /api/apex/goals/{goal_id}/decisions | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:104 |
| /api/apex/goals/{goal_id}/evidence | get, post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:105 |
| /api/apex/goals/{goal_id}/failures | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:106 |
| /api/apex/approvals | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:107 |
| /api/apex/approvals/{approval_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:108 |
| /api/apex/approvals/{approval_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:109 |
| /api/enterprise/hierarchy | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:110 |
| /api/enterprise/rfcs | get, post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:111 |
| /api/enterprise/rfcs/{rfc_id} | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:112 |
| /api/enterprise/rfcs/{rfc_id}/review | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:113 |
| /api/enterprise/rfcs/{rfc_id}/debate | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:114 |
| /api/enterprise/rfcs/{rfc_id}/gate | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:115 |
| /api/enterprise/treasury | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:116 |
| /api/enterprise/treasury/allocate | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:117 |
| /api/enterprise/treasury/reset-breaker | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:118 |
| /api/enterprise/telemetry | get | phoenix-api | crates/phoenix-api/src/routes/apex.rs:119 |
| /api/enterprise/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:120 |
| /api/enterprise/dag/validate | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:121 |
| /api/enterprise/rfc/verdict | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:122 |
| /api/enterprise/blackboard/consensus | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:123 |
| /api/enterprise/treasury/simulate | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:127 |
| /api/enterprise/release/attest | post | phoenix-api | crates/phoenix-api/src/routes/apex.rs:128 |
| /api/arena/tournament | post | phoenix-api | crates/phoenix-api/src/routes/arena.rs:20 |
| /v1/assistants | get, post | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:33 |
| /v1/assistants/{assistant_id} | delete, get | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:37 |
| /v1/threads | get, post | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:41 |
| /v1/threads/{thread_id} | get | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:42 |
| /v1/threads/{thread_id}/messages | get, post | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:43 |
| /v1/threads/{thread_id}/runs | get, post | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:47 |
| /v1/threads/{thread_id}/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/assistants.rs:51 |
| /api/audit | get | phoenix-api | crates/phoenix-api/src/routes/audit.rs:21 |
| /api/audit/{id} | get | phoenix-api | crates/phoenix-api/src/routes/audit.rs:22 |
| /api/v1/auth/setup-status | get | phoenix-api | crates/phoenix-api/src/routes/auth.rs:21 |
| /api/v1/auth/providers | get | phoenix-api | crates/phoenix-api/src/routes/auth.rs:22 |
| /api/v1/auth/roles | get | phoenix-api | crates/phoenix-api/src/routes/auth.rs:23 |
| /api/v1/auth/users | get | phoenix-api | crates/phoenix-api/src/routes/auth.rs:24 |
| /api/v1/auth/users/{user_id}/roles | put | phoenix-api | crates/phoenix-api/src/routes/auth.rs:25 |
| /api/v1/auth/initialize | post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:29 |
| /api/v1/auth/register | post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:30 |
| /api/v1/auth/login/local | post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:31 |
| /api/v1/auth/logout | post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:32 |
| /api/v1/auth/me | get | phoenix-api | crates/phoenix-api/src/routes/auth.rs:33 |
| /api/v1/auth/change-password | post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:34 |
| /api/v1/auth/pats | get, post | phoenix-api | crates/phoenix-api/src/routes/auth.rs:35 |
| /api/v1/auth/pats/{pat_id} | delete | phoenix-api | crates/phoenix-api/src/routes/auth.rs:36 |
| /api/user-profile | get, put | phoenix-api | crates/phoenix-api/src/routes/auth.rs:40 |
| /api/automations | get, post | phoenix-api | crates/phoenix-api/src/routes/automations.rs:28 |
| /api/automations/runs | get | phoenix-api | crates/phoenix-api/src/routes/automations.rs:29 |
| /api/automations/{id} | delete, get, patch | phoenix-api | crates/phoenix-api/src/routes/automations.rs:30 |
| /api/automations/{id}/runs | get | phoenix-api | crates/phoenix-api/src/routes/automations.rs:34 |
| /api/automations/{id}/run | post | phoenix-api | crates/phoenix-api/src/routes/automations.rs:35 |
| /api/automations/{id}/enable | post | phoenix-api | crates/phoenix-api/src/routes/automations.rs:36 |
| /api/automations/{id}/disable | post | phoenix-api | crates/phoenix-api/src/routes/automations.rs:37 |
| /api/autopilot/goals | post | phoenix-api | crates/phoenix-api/src/routes/autopilot.rs:22 |
| /api/autopilot/enroll | post | phoenix-api | crates/phoenix-api/src/routes/autopilot.rs:23 |
| /api/autopilot/goals/{goal_id} | delete | phoenix-api | crates/phoenix-api/src/routes/autopilot.rs:24 |
| /api/autopilot/status | get | phoenix-api | crates/phoenix-api/src/routes/autopilot.rs:28 |
| /api/self/capabilities | get | phoenix-api | crates/phoenix-api/src/routes/autopilot.rs:29 |
| /api/subagents/batches | get, post | phoenix-api | crates/phoenix-api/src/routes/batches.rs:21 |
| /api/subagents/batches/{batch_id}/tasks | get | phoenix-api | crates/phoenix-api/src/routes/batches.rs:25 |
| /api/subagents/batches/{batch_id}/tasks/{task_id} | patch | phoenix-api | crates/phoenix-api/src/routes/batches.rs:26 |
| /api/subagents/batches/{batch_id}/state | patch | phoenix-api | crates/phoenix-api/src/routes/batches.rs:30 |
| /api/brain/files | get | phoenix-api | crates/phoenix-api/src/routes/brain.rs:23 |
| /api/brain/files/{name} | get, put | phoenix-api | crates/phoenix-api/src/routes/brain.rs:24 |
| /api/brain/seed | post | phoenix-api | crates/phoenix-api/src/routes/brain.rs:25 |
| /api/brain/backups/{name} | get | phoenix-api | crates/phoenix-api/src/routes/brain.rs:26 |
| /api/brain/proposals | get, post | phoenix-api | crates/phoenix-api/src/routes/brain.rs:27 |
| /api/brain/proposals/{proposal_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/brain.rs:31 |
| /api/brain/proposals/{proposal_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/brain.rs:35 |
| /api/threads/{thread_id}/browser/stream | get | phoenix-api | crates/phoenix-api/src/routes/browser_stream.rs:32 |
| /api/runs/{run_id}/chat/events/stream | get | phoenix-api | crates/phoenix-api/src/routes/browser.rs:46 |
| /api/runs/{run_id}/inspector | get | phoenix-api | crates/phoenix-api/src/routes/browser.rs:47 |
| /api/approvals/{approval_id} | get | phoenix-api | crates/phoenix-api/src/routes/browser.rs:48 |
| /api/approvals/{approval_id}/resume/async | post | phoenix-api | crates/phoenix-api/src/routes/browser.rs:49 |
| /api/goals/{goal_id}/tasks/{task_id}/inspection | get | phoenix-api | crates/phoenix-api/src/routes/browser.rs:53 |
| /api/capability-mesh/capability | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:33 |
| /api/capability-mesh/records | get, post | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:34 |
| /api/capability-mesh/profiles | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:38 |
| /api/capability-mesh/profiles/{bot_name} | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:39 |
| /api/capability-mesh/calibration | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:40 |
| /api/capability-mesh/drift | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:41 |
| /api/capability-mesh/independence | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:42 |
| /api/capability-mesh/memory | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:43 |
| /api/capability-mesh/policy | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:44 |
| /api/capability-mesh/shadow | get | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:45 |
| /api/capability-mesh/compose | post | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:46 |
| /api/capability-mesh/route | post | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:47 |
| /api/capability-mesh/team | post | phoenix-api | crates/phoenix-api/src/routes/capability_mesh.rs:48 |
| /api/captures | delete, get | phoenix-api | crates/phoenix-api/src/routes/captures.rs:20 |
| /api/captures/coverage | get | phoenix-api | crates/phoenix-api/src/routes/captures.rs:21 |
| /api/captures/{id} | get | phoenix-api | crates/phoenix-api/src/routes/captures.rs:22 |
| /api/channels | get | phoenix-api | crates/phoenix-api/src/routes/channels.rs:26 |
| /api/channels/ | get | phoenix-api | crates/phoenix-api/src/routes/channels.rs:27 |
| /api/channels/bindings | get | phoenix-api | crates/phoenix-api/src/routes/channels.rs:28 |
| /api/channels/messages | get | phoenix-api | crates/phoenix-api/src/routes/channels.rs:29 |
| /api/channels/{channel_id}/health | get | phoenix-api | crates/phoenix-api/src/routes/channels.rs:30 |
| /api/channels/{channel_id}/send | post | phoenix-api | crates/phoenix-api/src/routes/channels.rs:31 |
| /api/channels/webhook/{channel_id} | post | phoenix-api | crates/phoenix-api/src/routes/channels.rs:32 |
| /api/checkpoints | get, post | phoenix-api | crates/phoenix-api/src/routes/checkpoints.rs:21 |
| /api/checkpoints/{id}/diff | get | phoenix-api | crates/phoenix-api/src/routes/checkpoints.rs:25 |
| /api/checkpoints/{id}/restore | post | phoenix-api | crates/phoenix-api/src/routes/checkpoints.rs:26 |
| /api/checkpoints/{id}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/checkpoints.rs:28 |
| /api/commands | get | phoenix-api | crates/phoenix-api/src/routes/commands.rs:26 |
| /api/commands/categories | get | phoenix-api | crates/phoenix-api/src/routes/commands.rs:27 |
| /api/commands/search | get | phoenix-api | crates/phoenix-api/src/routes/commands.rs:28 |
| /api/commands/execute | post | phoenix-api | crates/phoenix-api/src/routes/commands.rs:29 |
| /api/commands/auto-trigger | post | phoenix-api | crates/phoenix-api/src/routes/commands.rs:30 |
| /api/commands/lifecycle-rules | get | phoenix-api | crates/phoenix-api/src/routes/commands.rs:31 |
| /api/commands/phase-transition | post | phoenix-api | crates/phoenix-api/src/routes/commands.rs:32 |
| /api/companies/archetypes | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:55 |
| /api/companies/preview | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:56 |
| /api/companies/{slug}/charter | patch | phoenix-api | crates/phoenix-api/src/routes/companies.rs:57 |
| /api/companies/{slug}/state | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:58 |
| /api/companies/{slug}/archive | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:59 |
| /api/companies/{slug}/overview | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:60 |
| /api/companies/{slug}/metrics | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:61 |
| /api/companies/{slug}/org | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:62 |
| /api/companies/{slug}/work | get, post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:63 |
| /api/companies/{slug}/work/{task_id}/move | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:67 |
| /api/companies/{slug}/loop | get, patch | phoenix-api | crates/phoenix-api/src/routes/companies.rs:71 |
| /api/companies/{slug}/loop/tick | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:75 |
| /api/companies/{slug}/loop/rituals | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:76 |
| /api/companies/{slug}/projects | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:77 |
| /api/companies/{slug}/projects/index | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:78 |
| /api/companies/{slug}/groups | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:79 |
| /api/companies/{slug}/announce | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:80 |
| /api/companies/{slug}/schedules | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:84 |
| /api/companies/{slug}/approvals | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:85 |
| /api/companies/{slug}/approvals/{approval_id} | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:86 |
| /api/companies/{slug}/approvals/{approval_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:90 |
| /api/companies/{slug}/approvals/{approval_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:94 |
| /api/companies/{slug}/employees/{handle} | get | phoenix-api | crates/phoenix-api/src/routes/companies.rs:98 |
| /api/companies/{slug}/objectives | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:102 |
| /api/companies/{slug}/objectives/{objective_id} | delete | phoenix-api | crates/phoenix-api/src/routes/companies.rs:103 |
| /api/companies/{slug}/employees/clone | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:107 |
| /api/companies/{slug}/employees/terminate | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:111 |
| /api/companies/{slug}/employees/promote | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:115 |
| /api/companies/{slug}/employees/review | post | phoenix-api | crates/phoenix-api/src/routes/companies.rs:119 |
| /api/companies | get, post | phoenix-api | crates/phoenix-api/src/routes/company.rs:22 |
| /api/companies/{slug} | get | phoenix-api | crates/phoenix-api/src/routes/company.rs:23 |
| /api/companies/{slug}/employees | get, post | phoenix-api | crates/phoenix-api/src/routes/company.rs:24 |
| /api/companies/{slug}/figures | get, post | phoenix-api | crates/phoenix-api/src/routes/company.rs:28 |
| /api/threads/{thread_id}/context-windows | get | phoenix-api | crates/phoenix-api/src/routes/context_windows.rs:30 |
| /api/threads/{thread_id}/context-windows/search | get | phoenix-api | crates/phoenix-api/src/routes/context_windows.rs:34 |
| /api/threads/{thread_id}/context-windows/{seq} | get | phoenix-api | crates/phoenix-api/src/routes/context_windows.rs:38 |
| /api/goals/{goal_id}/contract | get, post | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:28 |
| /api/goals/{goal_id}/assessments | get, post | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:32 |
| /api/goals/{goal_id}/assessments/{assessment_id}/iterations | get, post | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:36 |
| /api/contracts/jobs | get, post | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:43 |
| /api/contracts/jobs/{job_id} | patch | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:44 |
| /api/runs/{run_id}/deliveries | get, post | phoenix-api | crates/phoenix-api/src/routes/contracts.rs:45 |
| /api/control/plans/{goal_id}/revisions | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:36 |
| /api/control/plans/revisions/{revision_id}/apply | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:40 |
| /api/control/plans/{goal_id}/history | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:44 |
| /api/control/goals/{goal_id}/assessment | get, put | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:46 |
| /api/control/goals/{goal_id}/assessment/iterations | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:50 |
| /api/control/scopes/{scope_id}/grants | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:55 |
| /api/control/scopes/{scope_id}/check/path | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:59 |
| /api/control/scopes/{scope_id}/check/external | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:63 |
| /api/control/worktrees | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:68 |
| /api/control/worktrees/{scope_id} | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:69 |
| /api/control/worktrees/{worktree_id}/changes | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:70 |
| /api/control/worktrees/{worktree_id}/integrate | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:74 |
| /api/control/sessions/{session_id}/snapshots | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:79 |
| /api/control/sessions/{session_id}/snapshots/current | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:83 |
| /api/control/imports | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:87 |
| /api/control/imports/{import_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:88 |
| /api/control/providers/diagnostics | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:93 |
| /api/control/providers/routes | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:97 |
| /api/control/providers/routes/{capability} | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:98 |
| /api/control/providers/{provider}/recent | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:99 |
| /api/control/runs/{run_id}/recovery | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:104 |
| /api/control/recovery/{recovery_id}/status | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:108 |
| /api/control/runs/{run_id}/ambiguous | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:112 |
| /api/control/ambiguous/{outcome_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:116 |
| /api/control/runs/{run_id}/background | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:121 |
| /api/control/background/{background_run_id}/state | post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:125 |
| /api/control/background/{background_run_id}/progress | get, post | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:129 |
| /api/control/background/{background_run_id} | get | phoenix-api | crates/phoenix-api/src/routes/control_plane.rs:133 |
| /api/council/cases | get, post | phoenix-api | crates/phoenix-api/src/routes/council.rs:24 |
| /api/council/cases/{case_id} | get | phoenix-api | crates/phoenix-api/src/routes/council.rs:25 |
| /api/council/cases/{case_id}/reviews | post | phoenix-api | crates/phoenix-api/src/routes/council.rs:26 |
| /api/cron/jobs | get, post | phoenix-api | crates/phoenix-api/src/routes/cron.rs:38 |
| /api/cron/jobs/{job_id} | get, patch | phoenix-api | crates/phoenix-api/src/routes/cron.rs:39 |
| /api/cron/jobs/{job_id} | delete | phoenix-api | crates/phoenix-api/src/routes/cron.rs:40 |
| /api/cron/jobs/{job_id}/run | post | phoenix-api | crates/phoenix-api/src/routes/cron.rs:41 |
| /api/cron/jobs/{job_id}/runs | get | phoenix-api | crates/phoenix-api/src/routes/cron.rs:42 |
| /api/cron/status | get | phoenix-api | crates/phoenix-api/src/routes/cron.rs:43 |
| /api/cron/preview | get | phoenix-api | crates/phoenix-api/src/routes/cron.rs:44 |
| /api/delegation/routing | get | phoenix-api | crates/phoenix-api/src/routes/delegation.rs:25 |
| /api/delegation/backend | put | phoenix-api | crates/phoenix-api/src/routes/delegation.rs:26 |
| /api/runs/{run_id}/delegations | get | phoenix-api | crates/phoenix-api/src/routes/delegation.rs:27 |
| /api/mcp/spend | get | phoenix-api | crates/phoenix-api/src/routes/delegation.rs:31 |
| /api/side-effects | get | phoenix-api | crates/phoenix-api/src/routes/effects.rs:21 |
| /api/side-effects/summary | get | phoenix-api | crates/phoenix-api/src/routes/effects.rs:22 |
| /api/side-effects/{id}/reconcile | post | phoenix-api | crates/phoenix-api/src/routes/effects.rs:23 |
| /api/memory/reminders | get, post | phoenix-api | crates/phoenix-api/src/routes/engines.rs:21 |
| /api/memory/procedures | get | phoenix-api | crates/phoenix-api/src/routes/engines.rs:25 |
| /api/memory/procedures/{id}/verdict | post | phoenix-api | crates/phoenix-api/src/routes/engines.rs:26 |
| /api/memory/utility | get, post | phoenix-api | crates/phoenix-api/src/routes/engines.rs:30 |
| /api/memory/extraction/health | get | phoenix-api | crates/phoenix-api/src/routes/engines.rs:36 |
| /api/memory/beliefs/check | post | phoenix-api | crates/phoenix-api/src/routes/engines.rs:39 |
| /api/enterprise/missions/pipeline | get | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1061 |
| /api/enterprise/missions/decompose | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1062 |
| /api/enterprise/sprints/compile | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1066 |
| /api/enterprise/sprints/{sprint_id}/step | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1067 |
| /api/enterprise/sprints/{sprint_id}/tasks/{task_id}/verify | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1071 |
| /api/enterprise/sprints/{sprint_id}/tasks/{task_id}/retry | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_pipeline.rs:1075 |
| /api/enterprise/council/releases | get | phoenix-api | crates/phoenix-api/src/routes/enterprise_releases.rs:245 |
| /api/enterprise/council/stage | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_releases.rs:246 |
| /api/enterprise/council/releases/{release_id}/benchmark | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_releases.rs:247 |
| /api/enterprise/council/releases/{release_id}/sign | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_releases.rs:251 |
| /api/enterprise/council/releases/{release_id}/promote | post | phoenix-api | crates/phoenix-api/src/routes/enterprise_releases.rs:255 |
| /api/estop | get, post | phoenix-api | crates/phoenix-api/src/routes/estop.rs:21 |
| /api/estops | get | phoenix-api | crates/phoenix-api/src/routes/estop.rs:22 |
| /api/estop/{id}/clear | post | phoenix-api | crates/phoenix-api/src/routes/estop.rs:23 |
| /api/evidence/records | get | phoenix-api | crates/phoenix-api/src/routes/evidence.rs:27 |
| /api/evidence/candidates | get | phoenix-api | crates/phoenix-api/src/routes/evidence.rs:28 |
| /api/action-ledger/intents | get | phoenix-api | crates/phoenix-api/src/routes/evidence.rs:29 |
| /api/action-ledger/receipts | get | phoenix-api | crates/phoenix-api/src/routes/evidence.rs:30 |
| /api/evolution/avo/mutate | post | phoenix-api | crates/phoenix-api/src/routes/evolution_adaptive.rs:25 |
| /api/evolution/bundles | post | phoenix-api | crates/phoenix-api/src/routes/evolution_adaptive.rs:26 |
| /api/evolution/recursion | post | phoenix-api | crates/phoenix-api/src/routes/evolution_adaptive.rs:27 |
| /api/evolution/self-tuning | post | phoenix-api | crates/phoenix-api/src/routes/evolution_adaptive.rs:28 |
| /api/evolution/metacompiler | post | phoenix-api | crates/phoenix-api/src/routes/evolution_adaptive.rs:29 |
| /api/evolution | get, post | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:37 |
| /api/evolution/targets | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:41 |
| /api/evolution/config | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:42 |
| /api/evolution/versions | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:43 |
| /api/evolution/{experiment_id} | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:44 |
| /api/evolution/{experiment_id}/candidates | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:45 |
| /api/evolution/{experiment_id}/evaluations | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:49 |
| /api/evolution/{experiment_id}/report | get | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:53 |
| /api/evolution/{experiment_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:54 |
| /api/evolution/{experiment_id}/promote | post | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:58 |
| /api/evolution/{experiment_id}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/evolution.rs:62 |
| /api/experience | get, post | phoenix-api | crates/phoenix-api/src/routes/experience.rs:24 |
| /api/experience/{id}/outcome | post | phoenix-api | crates/phoenix-api/src/routes/experience.rs:28 |
| /api/experience/retire | post | phoenix-api | crates/phoenix-api/src/routes/experience.rs:29 |
| /api/experts | get, post | phoenix-api | crates/phoenix-api/src/routes/experts.rs:21 |
| /api/experts/route | post | phoenix-api | crates/phoenix-api/src/routes/experts.rs:22 |
| /api/experts/{id} | delete | phoenix-api | crates/phoenix-api/src/routes/experts.rs:23 |
| /api/presets | get | phoenix-api | crates/phoenix-api/src/routes/experts.rs:24 |
| /api/subagents/extensions | get | phoenix-api | crates/phoenix-api/src/routes/experts.rs:25 |
| /api/live-sources | get | phoenix-api | crates/phoenix-api/src/routes/experts.rs:26 |
| /api/live-sources/plan | post | phoenix-api | crates/phoenix-api/src/routes/experts.rs:27 |
| /api/ast-grep/search | post | phoenix-api | crates/phoenix-api/src/routes/experts.rs:28 |
| /api/goal-integrity/audit | post | phoenix-api | crates/phoenix-api/src/routes/goal_integrity.rs:25 |
| /api/graph/health | get | phoenix-api | crates/phoenix-api/src/routes/graph.rs:26 |
| /api/graph/stats | get | phoenix-api | crates/phoenix-api/src/routes/graph.rs:27 |
| /api/graph/ingest | post | phoenix-api | crates/phoenix-api/src/routes/graph.rs:28 |
| /api/graph/query | post | phoenix-api | crates/phoenix-api/src/routes/graph.rs:29 |
| /api/graph/analyze | post | phoenix-api | crates/phoenix-api/src/routes/graph.rs:30 |
| /api/graph/entities | get | phoenix-api | crates/phoenix-api/src/routes/graph.rs:31 |
| /api/graph/entities/{entity_id} | get | phoenix-api | crates/phoenix-api/src/routes/graph.rs:32 |
| /api/graph/communities | get | phoenix-api | crates/phoenix-api/src/routes/graph.rs:33 |
| /api/groups/{name}/coordination | get | phoenix-api | crates/phoenix-api/src/routes/group_coordination.rs:103 |
| /api/groups/{name}/coordination/claims | post | phoenix-api | crates/phoenix-api/src/routes/group_coordination.rs:104 |
| /api/groups/{name}/coordination/claims/{claim_id}/release | post | phoenix-api | crates/phoenix-api/src/routes/group_coordination.rs:108 |
| /api/groups/{name}/coordination/claims/{claim_id}/reclaim | post | phoenix-api | crates/phoenix-api/src/routes/group_coordination.rs:112 |
| /api/groups/{name}/reconcile | post | phoenix-api | crates/phoenix-api/src/routes/group_coordination.rs:116 |
| /api/groups/{name}/parents | get, post | phoenix-api | crates/phoenix-api/src/routes/groups_nested.rs:35 |
| /api/groups/{name}/parents/{parent_id} | delete | phoenix-api | crates/phoenix-api/src/routes/groups_nested.rs:39 |
| /api/groups/{name}/relays | post | phoenix-api | crates/phoenix-api/src/routes/groups_nested.rs:43 |
| /api/groups/{name}/authority | get | phoenix-api | crates/phoenix-api/src/routes/groups_nested.rs:44 |
| /api/groups | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:28 |
| /api/groups/tree | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:29 |
| /api/groups/by-project/{project_id} | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:30 |
| /api/groups/mentions/preview | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:31 |
| /api/groups/{name} | delete, get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:33 |
| /api/groups/{name}/lifecycle | patch, put | phoenix-api | crates/phoenix-api/src/routes/groups.rs:34 |
| /api/groups/{name}/profile | get, patch | phoenix-api | crates/phoenix-api/src/routes/groups.rs:38 |
| /api/groups/{name}/roster | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:43 |
| /api/groups/{name}/members | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:44 |
| /api/groups/{name}/members/{bot_name} | delete | phoenix-api | crates/phoenix-api/src/routes/groups.rs:48 |
| /api/groups/{name}/members/{bot_name}/exclude | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:52 |
| /api/groups/{name}/messages | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:60 |
| /api/groups/{name}/messages/{message_id} | delete, patch | phoenix-api | crates/phoenix-api/src/routes/groups.rs:64 |
| /api/groups/{name}/messages/{message_id}/reactions | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:68 |
| /api/groups/{name}/messages/{message_id}/pin | delete, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:72 |
| /api/groups/{name}/messages/{message_id}/read | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:76 |
| /api/groups/{name}/messages/{message_id}/readers | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:80 |
| /api/groups/{name}/messages/{message_id}/thread | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:84 |
| /api/groups/{name}/messages/{message_id}/forward | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:88 |
| /api/groups/{name}/pinned | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:92 |
| /api/groups/{name}/unread | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:93 |
| /api/groups/{name}/threads | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:94 |
| /api/groups/{name}/typing | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:97 |
| /api/groups/{name}/presence | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:102 |
| /api/groups/{name}/activity | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:103 |
| /api/groups/{name}/activity/{bot_name} | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:104 |
| /api/groups/{name}/activity/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:108 |
| /api/groups/{name}/activity/reconcile | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:109 |
| /api/groups/{name}/attendance | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:110 |
| /api/groups/{name}/roll_call | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:111 |
| /api/groups/{name}/claims | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:113 |
| /api/groups/{name}/claims/{claim_id} | delete | phoenix-api | crates/phoenix-api/src/routes/groups.rs:117 |
| /api/groups/{name}/claims/{claim_id}/reclaim | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:121 |
| /api/groups/{name}/rules | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:126 |
| /api/groups/{name}/rules/preview | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:130 |
| /api/groups/{name}/rules/{rule_id} | delete | phoenix-api | crates/phoenix-api/src/routes/groups.rs:131 |
| /api/groups/{name}/links | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:133 |
| /api/groups/{name}/links/reorder | patch | phoenix-api | crates/phoenix-api/src/routes/groups.rs:137 |
| /api/groups/{name}/links/{link_id} | delete | phoenix-api | crates/phoenix-api/src/routes/groups.rs:138 |
| /api/groups/{name}/goals | get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:140 |
| /api/groups/{name}/goals/{goal_id} | patch, put | phoenix-api | crates/phoenix-api/src/routes/groups.rs:144 |
| /api/groups/{name}/children | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:149 |
| /api/groups/{name}/descendants | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:150 |
| /api/groups/{name}/ancestors | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:151 |
| /api/groups/{name}/clone | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:153 |
| /api/groups/{name}/move | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:154 |
| /api/groups/{name}/promote | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:155 |
| /api/groups/{name}/subgroups | post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:156 |
| /api/groups/{name}/policy | get, patch, put | phoenix-api | crates/phoenix-api/src/routes/groups.rs:157 |
| /api/groups/{name}/project-link | delete, get, post | phoenix-api | crates/phoenix-api/src/routes/groups.rs:162 |
| /api/groups/{name}/events | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:168 |
| /api/groups/{name}/search | get | phoenix-api | crates/phoenix-api/src/routes/groups.rs:169 |
| /api/harness/config | get | phoenix-api | crates/phoenix-api/src/routes/harness.rs:29 |
| /api/harness/runs | get | phoenix-api | crates/phoenix-api/src/routes/harness.rs:30 |
| /api/harness/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/harness.rs:31 |
| /api/harness/runs/{run_id}/selections | get | phoenix-api | crates/phoenix-api/src/routes/harness.rs:32 |
| /api/harness/lessons | get | phoenix-api | crates/phoenix-api/src/routes/harness.rs:36 |
| /api/hashline/read | post | phoenix-api | crates/phoenix-api/src/routes/hashline.rs:26 |
| /api/hashline/edit | post | phoenix-api | crates/phoenix-api/src/routes/hashline.rs:27 |
| /api/invariants | get | phoenix-api | crates/phoenix-api/src/routes/invariants.rs:20 |
| /api/intelligence/inventory | get | phoenix-api | crates/phoenix-api/src/routes/inventory.rs:26 |
| /api/intelligence/inventory/{registry} | get | phoenix-api | crates/phoenix-api/src/routes/inventory.rs:27 |
| /api/feedback | get, post | phoenix-api | crates/phoenix-api/src/routes/learning.rs:26 |
| /api/feedback/stats | get | phoenix-api | crates/phoenix-api/src/routes/learning.rs:27 |
| /api/feedback/opportunities | get | phoenix-api | crates/phoenix-api/src/routes/learning.rs:28 |
| /api/decisions | get | phoenix-api | crates/phoenix-api/src/routes/learning.rs:29 |
| /api/decisions/clear | post | phoenix-api | crates/phoenix-api/src/routes/learning.rs:30 |
| /api/epistemic/beliefs | get | phoenix-api | crates/phoenix-api/src/routes/learning.rs:31 |
| /api/epistemic/beliefs/{key} | post | phoenix-api | crates/phoenix-api/src/routes/learning.rs:32 |
| /api/epistemic/contradictions | get | phoenix-api | crates/phoenix-api/src/routes/learning.rs:33 |
| /api/letta/status | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:39 |
| /api/letta/blocks | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:40 |
| /api/letta/blocks/{label} | get, put | phoenix-api | crates/phoenix-api/src/routes/letta.rs:41 |
| /api/letta/blocks/{label}/edit | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:42 |
| /api/letta/blocks/{label}/revisions | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:43 |
| /api/letta/memfs | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:44 |
| /api/letta/memfs/sync | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:45 |
| /api/letta/memfs/commits | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:46 |
| /api/letta/subagents | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:47 |
| /api/letta/commands | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:48 |
| /api/letta/commands/{name}/expand | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:49 |
| /api/letta/search | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:50 |
| /api/letta/search/index | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:51 |
| /api/letta/dreams | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:52 |
| /api/letta/dreams/start | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:53 |
| /api/letta/dreams/proposals | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:54 |
| /api/letta/dreams/proposals/{proposal_id}/decide | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:55 |
| /api/letta/mods | get | phoenix-api | crates/phoenix-api/src/routes/letta.rs:59 |
| /api/letta/mods/{mod_id}/state | post | phoenix-api | crates/phoenix-api/src/routes/letta.rs:60 |
| /api/lifecycle/intent | post | phoenix-api | crates/phoenix-api/src/routes/lifecycle.rs:20 |
| /api/threads/{thread_id}/mcp-tasks | get | phoenix-api | crates/phoenix-api/src/routes/mcp_tasks.rs:188 |
| /api/threads/{thread_id}/mcp-tasks/{task_id} | get | phoenix-api | crates/phoenix-api/src/routes/mcp_tasks.rs:189 |
| /api/threads/{thread_id}/mcp-tasks/{task_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/mcp_tasks.rs:193 |
| /api/memory/status | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:23 |
| /api/memory | delete | phoenix-api | crates/phoenix-api/src/routes/memory.rs:24 |
| /api/memory/config | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:25 |
| /api/memory/export | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:26 |
| /api/memory/import | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:27 |
| /api/memory/reload | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:28 |
| /api/memory/facts | get, post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:29 |
| /api/memory/facts/{fact_id} | delete, patch | phoenix-api | crates/phoenix-api/src/routes/memory.rs:30 |
| /api/memory/prospective | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:34 |
| /api/memory/prospective/{item_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:35 |
| /api/memory/prospective/{item_id}/complete | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:39 |
| /api/memory/cognitive/overview | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:43 |
| /api/memory/cognitive/conflicts | get | phoenix-api | crates/phoenix-api/src/routes/memory.rs:44 |
| /api/memory/cognitive/episodic | get, post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:45 |
| /api/memory/cognitive/episodic/{trace_id} | delete | phoenix-api | crates/phoenix-api/src/routes/memory.rs:49 |
| /api/memory/cognitive/semantic | get, post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:53 |
| /api/memory/cognitive/semantic/{node_id} | delete | phoenix-api | crates/phoenix-api/src/routes/memory.rs:57 |
| /api/memory/cognitive/procedural | get, post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:61 |
| /api/memory/cognitive/procedural/{skill_id} | delete | phoenix-api | crates/phoenix-api/src/routes/memory.rs:65 |
| /api/memory/cognitive/working | delete, get, post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:69 |
| /api/memory/cognitive/consolidate | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:73 |
| /api/memory/cognitive/recall | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:74 |
| /api/memory/cognitive/reconcile | post | phoenix-api | crates/phoenix-api/src/routes/memory.rs:75 |
| /api/models/moa | get | phoenix-api | crates/phoenix-api/src/routes/models.rs:16 |
| /api/models/moa/run | post | phoenix-api | crates/phoenix-api/src/routes/models.rs:17 |
| /api/models/discovery | get | phoenix-api | crates/phoenix-api/src/routes/models.rs:18 |
| /api/models/discovery/refresh | post | phoenix-api | crates/phoenix-api/src/routes/models.rs:19 |
| /api/mods | get | phoenix-api | crates/phoenix-api/src/routes/mods.rs:26 |
| /api/mods/audit | get | phoenix-api | crates/phoenix-api/src/routes/mods.rs:27 |
| /api/mods/holds | get, post | phoenix-api | crates/phoenix-api/src/routes/mods.rs:28 |
| /api/mods/holds/{id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/mods.rs:29 |
| /api/mods/preview | post | phoenix-api | crates/phoenix-api/src/routes/mods.rs:30 |
| /api/multimodal/voice | get | phoenix-api | crates/phoenix-api/src/routes/multimodal_voice.rs:41 |
| /api/ops/status | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:139 |
| /api/ops/version | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:140 |
| /api/ops/runtime | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:141 |
| /api/ops/readiness | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:142 |
| /api/ops/metrics | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:143 |
| /api/ops/resources | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:144 |
| /api/ops/event-loop | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:145 |
| /api/ops/integration-health | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:146 |
| /api/ops/reliability | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:147 |
| /api/ops/advice | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:148 |
| /api/ops/context-windows | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:149 |
| /api/ops/network | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:150 |
| /api/ops/network/recheck | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:151 |
| /api/security/audit | get, post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:152 |
| /api/failures/taxonomy | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:157 |
| /api/runs/{run_id}/supervision | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:159 |
| /api/ops/execution-modes | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:160 |
| /api/intelligence/forecast | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:162 |
| /api/intelligence/calibration | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:163 |
| /api/artifacts | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:165 |
| /api/runs/{run_id}/artifacts | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:166 |
| /api/file-write-intents | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:168 |
| /api/file-write-intents/{intent_id}/reconcile | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:169 |
| /api/system/vitals | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:174 |
| /api/system/capabilities | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:175 |
| /api/system/history | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:176 |
| /api/system/alerts | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:177 |
| /api/system/processes | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:178 |
| /api/system/network/interfaces | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:179 |
| /api/console/stats | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:181 |
| /api/console/runs | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:182 |
| /api/console/usage | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:183 |
| /api/console/insights | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:184 |
| /api/notifications | get, post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:186 |
| /api/notifications/preferences | get, patch | phoenix-api | crates/phoenix-api/src/routes/operations.rs:190 |
| /api/notifications/unread-count | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:194 |
| /api/notifications/read-all | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:195 |
| /api/notifications/{notification_id}/read | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:196 |
| /api/notifications/test | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:197 |
| /api/benchmarks/suites | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:199 |
| /api/benchmarks/results | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:200 |
| /api/benchmarks/suites/{name}/run | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:201 |
| /api/credentials/pending | get, post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:202 |
| /api/credentials/submit | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:206 |
| /api/credentials/clear | delete, post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:207 |
| /api/suggestions/config | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:212 |
| /api/input-polish | post | phoenix-api | crates/phoenix-api/src/routes/operations.rs:213 |
| /api/features | get | phoenix-api | crates/phoenix-api/src/routes/operations.rs:214 |
| /api/threads/restore | post | phoenix-api | crates/phoenix-api/src/routes/operator.rs:30 |
| /api/threads/{thread_id}/bot | get, put | phoenix-api | crates/phoenix-api/src/routes/operator.rs:31 |
| /api/projects/{project_id}/members | get, post | phoenix-api | crates/phoenix-api/src/routes/operator.rs:35 |
| /api/projects/{project_id}/members/{bot_id} | delete | phoenix-api | crates/phoenix-api/src/routes/operator.rs:39 |
| /api/projects/{project_id}/lead | get | phoenix-api | crates/phoenix-api/src/routes/operator.rs:43 |
| /api/artifacts/verify | post | phoenix-api | crates/phoenix-api/src/routes/operator.rs:44 |
| /api/computer/policy | get, put | phoenix-api | crates/phoenix-api/src/routes/operator.rs:45 |
| /api/computer/dispatch | post | phoenix-api | crates/phoenix-api/src/routes/operator.rs:46 |
| /api/agents/check | get | phoenix-api | crates/phoenix-api/src/routes/parity/agents_ext.rs:197 |
| /api/agents | post | phoenix-api | crates/phoenix-api/src/routes/parity/agents_ext.rs:198 |
| /api/agents/{name} | delete, get, put | phoenix-api | crates/phoenix-api/src/routes/parity/agents_ext.rs:199 |
| /api/apex/sessions/{session_id} | delete | phoenix-api | crates/phoenix-api/src/routes/parity/apex_tail.rs:43 |
| /api/apex/sessions/{session_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/apex_tail.rs:47 |
| /api/apex/sessions/{session_id}/state | post | phoenix-api | crates/phoenix-api/src/routes/parity/apex_tail.rs:51 |
| /api/arena/estimate | post | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:44 |
| /api/arena/runs | post | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:45 |
| /api/arena/runs/{run_id} | delete, get | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:46 |
| /api/arena/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:47 |
| /api/arena/runs/{run_id}/pairings | get | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:48 |
| /api/arena/runs/{run_id}/winner | get | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:49 |
| /api/arena/runs/{run_id}/card | post | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:50 |
| /api/arena/runs/{run_id}/stop | post | phoenix-api | crates/phoenix-api/src/routes/parity/arena_ext.rs:51 |
| /api/autonomy/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:51 |
| /api/autonomy/sentinel/kinds | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:52 |
| /api/autonomy/sentinel/reports | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:53 |
| /api/autonomy/sentinel/run | post | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:54 |
| /api/autonomy/sentinel/signals | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:55 |
| /api/autonomy/sentinel/analytics | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:56 |
| /api/autonomy/sentinel/escalations | get | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:57 |
| /api/autonomy/sentinel/escalations/{escalation_id}/acknowledge | post | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:58 |
| /api/autonomy/sentinel/escalations/{escalation_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/parity/autonomy.rs:62 |
| /api/channels/providers | get | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:240 |
| /api/channels/{channel}/runtime-config | delete, post | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:241 |
| /api/channels/{channel}/connect | post | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:245 |
| /api/channels/{channel}/redeem | post | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:246 |
| /api/channels/{channel}/activate | post | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:247 |
| /api/channels/{channel}/restart | post | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:248 |
| /api/channels/connections | get | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:249 |
| /api/channels/connections/{connection_id} | delete | phoenix-api | crates/phoenix-api/src/routes/parity/channels_ext.rs:250 |
| /api/company/bootstrap | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:54 |
| /api/company/executive-digest | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:55 |
| /api/company/discover-work | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:56 |
| /api/company/strategy/replan | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:57 |
| /api/company/responsibilities/transfer | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:58 |
| /api/company/retrospective | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:62 |
| /api/company/evolution-journal | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:63 |
| /api/company/swarm/bots | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:64 |
| /api/company/production-line/submit | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:65 |
| /api/company/production-line/advance | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:69 |
| /api/company/kanban/sync | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:73 |
| /api/company/kanban/events/log | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:74 |
| /api/company/kanban/agent-check-in | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:75 |
| /api/company/{org_id}/pause | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:76 |
| /api/company/{org_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:77 |
| /api/company/groups | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:78 |
| /api/company/groups/create | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:79 |
| /api/company/groups/message | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:80 |
| /api/company/groups/{channel_id}/messages | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:81 |
| /api/company/attendance/pulse | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:85 |
| /api/company/attendance/check-and-heal | post | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:86 |
| /api/company/attendance/roll-call | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:90 |
| /api/company/archetypes | get | phoenix-api | crates/phoenix-api/src/routes/parity/company_ops.rs:91 |
| /api/completion/health | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:224 |
| /api/completion/checks | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:225 |
| /api/completion/scopes | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:226 |
| /api/completion/scopes/{scope_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:230 |
| /api/completion/scopes/{scope_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:234 |
| /api/completion/scopes/{scope_id}/start | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:235 |
| /api/completion/scopes/{scope_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:236 |
| /api/completion/scopes/{scope_id}/contract | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:240 |
| /api/completion/scopes/{scope_id}/contract/revise | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:244 |
| /api/completion/scopes/{scope_id}/dispatch | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:248 |
| /api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/confirm | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:252 |
| /api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/return | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:256 |
| /api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/launch-failed | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:260 |
| /api/completion/scopes/{scope_id}/tasks | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:264 |
| /api/completion/scopes/{scope_id}/tasks/{task_id}/block | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:268 |
| /api/completion/scopes/{scope_id}/tasks/{task_id}/verify | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:272 |
| /api/completion/scopes/{scope_id}/gates | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:276 |
| /api/completion/scopes/{scope_id}/gates/{gate}/run | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:277 |
| /api/completion/scopes/{scope_id}/gates/{gate}/review | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:281 |
| /api/completion/scopes/{scope_id}/gates/{gate}/approve | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:285 |
| /api/completion/scopes/{scope_id}/gates/{gate}/revoke | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:289 |
| /api/completion/scopes/{scope_id}/gates/{gate}/approval | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:293 |
| /api/completion/scopes/{scope_id}/schedule | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:297 |
| /api/completion/scopes/{scope_id}/recover | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:301 |
| /api/completion/scopes/{scope_id}/reconciliation | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:305 |
| /api/completion/scopes/{scope_id}/finalization/preview | get | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:309 |
| /api/completion/scopes/{scope_id}/finalize | post | phoenix-api | crates/phoenix-api/src/routes/parity/completion.rs:313 |
| /api/evolution/candidates | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:40 |
| /api/evolution/candidates/{candidate_id}/benchmark | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:41 |
| /api/evolution/candidates/{candidate_id}/gate | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:45 |
| /api/evolution/candidates/{candidate_id}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:49 |
| /api/evolution/identity | get | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:53 |
| /api/evolution/update-check | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:54 |
| /api/evolution/update-state | get | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:55 |
| /api/evolution/update-apply | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:56 |
| /api/evolution/update-skip | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:57 |
| /api/evolution/update-recover | post | phoenix-api | crates/phoenix-api/src/routes/parity/evolution_ext.rs:58 |
| /api/models/free/chat | post | phoenix-api | crates/phoenix-api/src/routes/parity/free_router.rs:875 |
| /api/models/free/sync | post | phoenix-api | crates/phoenix-api/src/routes/parity/free_router.rs:876 |
| /api/models/free/router | get | phoenix-api | crates/phoenix-api/src/routes/parity/free_router.rs:877 |
| /api/gateway/enterprise/{*rest} | unknown | phoenix-api | crates/phoenix-api/src/routes/parity/gateway_aliases.rs:31 |
| /api/goals/contracts | post | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:28 |
| /api/goals/contracts/{contract_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:29 |
| /api/goals/contracts/{contract_id}/plans | post | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:30 |
| /api/goals/contracts/{contract_id}/plans/{version}/approve | post | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:34 |
| /api/goals/contracts/{contract_id}/attempts | post | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:38 |
| /api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition | post | phoenix-api | crates/phoenix-api/src/routes/parity/goals_ext.rs:42 |
| /api/harness/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:64 |
| /api/harness/bundles | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:65 |
| /api/harness/promotions | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:66 |
| /api/harness/candidates/{candidate_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:67 |
| /api/harness/candidates/{candidate_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:71 |
| /api/harness/experiences/{experience_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:75 |
| /api/harness/runs/{run_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:79 |
| /api/harness/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:80 |
| /api/harness/active/{bundle_id}/activate | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:81 |
| /api/harness/active/{bundle_id}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:82 |
| /api/harness/runs | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:84 |
| /api/harness/runs/{run_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:85 |
| /api/harness/bundles/{bundle_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:86 |
| /api/harness/bundles/{bundle_id}/diff | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:87 |
| /api/harness/experiences | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:88 |
| /api/harness/experiences/maintain | post | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:89 |
| /api/harness/budgets | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:93 |
| /api/harness/{*rest} | get | phoenix-api | crates/phoenix-api/src/routes/parity/harness.rs:94 |
| /api/integrations/lark/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:53 |
| /api/integrations/lark/install | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:54 |
| /api/integrations/lark/config/start | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:55 |
| /api/integrations/lark/config/complete | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:56 |
| /api/integrations/lark/config/credentials | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:57 |
| /api/integrations/lark/auth/start | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:61 |
| /api/integrations/lark/auth/complete | post | phoenix-api | crates/phoenix-api/src/routes/parity/integrations.rs:62 |
| /api/intelligence/state | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:71 |
| /api/intelligence/mode | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:72 |
| /api/intelligence/capabilities | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:73 |
| /api/intelligence/inventory/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:74 |
| /api/intelligence/experts | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:75 |
| /api/intelligence/experts/weak | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:76 |
| /api/intelligence/experts/graph | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:77 |
| /api/intelligence/experts/{expert_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:78 |
| /api/intelligence/experts/{expert_id}/lineage | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:79 |
| /api/intelligence/experts/{expert_id}/prune-eligibility | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:83 |
| /api/intelligence/learning | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:87 |
| /api/intelligence/journal | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:88 |
| /api/intelligence/replay | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:89 |
| /api/intelligence/regressions | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:90 |
| /api/intelligence/snapshots | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:91 |
| /api/intelligence/investigations | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:92 |
| /api/intelligence/paging | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:93 |
| /api/intelligence/health | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:94 |
| /api/intelligence/difficulty | get | phoenix-api | crates/phoenix-api/src/routes/parity/intelligence.rs:95 |
| /api/mcp/config | patch, put | phoenix-api | crates/phoenix-api/src/routes/parity/mcp_ext.rs:38 |
| /api/mcp/config/server | put | phoenix-api | crates/phoenix-api/src/routes/parity/mcp_ext.rs:39 |
| /api/mcp/config/servers/{server_name} | delete | phoenix-api | crates/phoenix-api/src/routes/parity/mcp_ext.rs:40 |
| /api/mcp/cache/reset | post | phoenix-api | crates/phoenix-api/src/routes/parity/mcp_ext.rs:41 |
| /api/missions/{mission_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:38 |
| /api/missions/{mission_id}/transition | post | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:39 |
| /api/missions/{mission_id}/threads | post | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:43 |
| /api/missions/{mission_id}/artifacts | post | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:47 |
| /api/missions/{mission_id}/observations | post | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:51 |
| /api/missions/{mission_id}/acceptance | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:55 |
| /api/missions/{mission_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:59 |
| /api/missions/{mission_id}/events/history | get | phoenix-api | crates/phoenix-api/src/routes/parity/missions_ext.rs:60 |
| /api/mods/chain | get | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:41 |
| /api/mods/ui-cards | get | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:42 |
| /api/mods/audit/export | get | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:43 |
| /api/mods/state | get | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:44 |
| /api/mods/holds/{hold_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:45 |
| /api/mods/holds/{hold_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:46 |
| /api/mods/commands/{command_name} | post | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:47 |
| /api/mods/{mod_name} | get | phoenix-api | crates/phoenix-api/src/routes/parity/mods_ext.rs:48 |
| /api/company/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:55 |
| /api/company/kpis | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:56 |
| /api/company/attendance/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:57 |
| /api/company/kanban/tasks | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:58 |
| /api/company/kanban/tasks/{task_id}/update | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:62 |
| /api/company/kanban/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:66 |
| /api/multimodal/capabilities | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:67 |
| /api/multimodal/ocr | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:68 |
| /api/multimodal/stt | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:72 |
| /api/multimodal/tts | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:76 |
| /api/multimodal/image-gen | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:77 |
| /api/multimodal/requests | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:78 |
| /api/multimodal/requests/{request_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:79 |
| /api/multimodal/requests/{request_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:83 |
| /api/arena/config | get, put | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:87 |
| /api/arena/profiles | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:88 |
| /api/arena/runs | get | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:89 |
| /api/arena/runs/{run_id}/start | post | phoenix-api | crates/phoenix-api/src/routes/parity/office.rs:90 |
| /api/deliberation/run | post | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:51 |
| /api/deliberation/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:52 |
| /api/rsi/predictive/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:53 |
| /api/rsi/predictive/calibration | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:54 |
| /api/enterprise/csuite | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:58 |
| /api/enterprise/departments | post | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:59 |
| /api/enterprise/discovery | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:60 |
| /api/assistants/search | post | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:61 |
| /api/assistants/{assistant_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:62 |
| /api/assistants/{assistant_id}/graph | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:63 |
| /api/assistants/{assistant_id}/schemas | get | phoenix-api | crates/phoenix-api/src/routes/parity/ops_tail.rs:64 |
| /api/peer-network/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:115 |
| /api/peer-network/peers | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:116 |
| /api/peer-network/discover | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:117 |
| /api/peer-network/github/publish | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:118 |
| /api/peer-network/pair | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:119 |
| /api/peer-network/pair/rotate | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:120 |
| /api/peer-network/invite | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:121 |
| /api/peer-network/invite/redeem | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:122 |
| /api/peer-network/peers/{peer_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:123 |
| /api/peer-network/peers/{peer_id}/trust | patch | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:124 |
| /api/peer-network/peers/{peer_id}/auto-reply | patch | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:125 |
| /api/peer-network/conversations | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:129 |
| /api/peer-network/conversations/{conversation_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:133 |
| /api/peer-network/conversations/{conversation_id}/messages | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:137 |
| /api/peer-network/messages | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:141 |
| /api/peer-network/messages/{message_id}/read | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:142 |
| /api/peer-network/transcripts | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:143 |
| /api/peer-network/transcripts/search | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:144 |
| /api/peer-network/transcripts/analytics | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:145 |
| /api/peer-network/transcripts/{conversation_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:149 |
| /api/peer-network/transcripts/{conversation_id}/turns/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:153 |
| /api/peer-network/transcripts/{conversation_id}/turns/{run_id}/trace | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:157 |
| /api/peer-network/transcripts/{conversation_id}/export | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:161 |
| /api/peer-network/card | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:165 |
| /.well-known/agent.json | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:166 |
| /.well-known/agent-card.json | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:167 |
| /api/peer-network/remote/pair | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:168 |
| /api/peer-network/inbound/messages | post | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:169 |
| /api/peer-network/ws | get | phoenix-api | crates/phoenix-api/src/routes/parity/peer_network.rs:170 |
| /api/projects/{project_id}/perpetual/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:52 |
| /api/projects/{project_id}/perpetual/start | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:56 |
| /api/projects/{project_id}/perpetual/stop | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:60 |
| /api/projects/{project_id}/perpetual/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:64 |
| /api/projects/{project_id}/perpetual/discover | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:68 |
| /api/projects/{project_id}/perpetual/consolidate | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:72 |
| /api/projects/{project_id}/meta-compiler/compile | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:76 |
| /api/projects/{project_id}/meta-compiler/lineage | get | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:80 |
| /api/projects/{project_id}/meta-compiler/benchmark | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:84 |
| /api/projects/{project_id}/meta-compiler/hotswap | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:88 |
| /api/projects/{project_id}/meta-compiler/rollback | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:92 |
| /api/projects/{project_id}/self-config/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:96 |
| /api/projects/{project_id}/self-config/infer | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:100 |
| /api/projects/{project_id}/self-config/tune | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:104 |
| /api/projects/{project_id}/rsi/cycle | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:108 |
| /api/projects/{project_id}/rsi/status | get | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:109 |
| /api/projects/{project_id}/avo/lineage | get | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:110 |
| /api/projects/{project_id}/perpetual/goals | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:111 |
| /api/projects/{project_id}/avo/iterate | post | phoenix-api | crates/phoenix-api/src/routes/parity/projects.rs:115 |
| /api/scheduled-tasks | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:42 |
| /api/scheduled-tasks/{job_id}/pause | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:43 |
| /api/scheduled-tasks/{job_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:44 |
| /api/scheduled-tasks/{job_id}/runs | get | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:45 |
| /api/scheduled-tasks/{job_id}/trigger | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:46 |
| /api/scheduled-tasks/blueprints | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:47 |
| /api/scheduled-tasks/blueprints/{blueprint_id}/launch | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:51 |
| /api/scheduled-tasks/queue-health | get | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:55 |
| /api/scheduled-tasks/preview-cron | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:56 |
| /api/scheduled-tasks/incidents/{incident_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:57 |
| /api/scheduled-tasks/{job_id} | delete, get, patch | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:61 |
| /api/scheduled-tasks/{job_id}/deliveries | get | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:65 |
| /api/scheduled-tasks/{job_id}/deliveries/claim | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:69 |
| /api/scheduled-tasks/{job_id}/deliveries/{occurrence_id}/mark | post | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:73 |
| /api/scheduled-tasks/{job_id}/incidents | get | phoenix-api | crates/phoenix-api/src/routes/parity/scheduled.rs:77 |
| /api/bots/handoff | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:58 |
| /api/bots/route-task | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:59 |
| /api/bots/working | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:60 |
| /api/jobs | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:61 |
| /api/jobs/{job_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:62 |
| /api/missions | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:63 |
| /api/mcp/config | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:64 |
| /api/mcp/config/servers | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:65 |
| /api/mods/commands | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:66 |
| /api/mods/holds/{scope}/{target} | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:67 |
| /api/evolution/ledger | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:68 |
| /api/goals/contracts | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:69 |
| /api/groups/{name}/runs | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:70 |
| /api/groups/{name}/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:74 |
| /api/groups/by-project/{project_id} | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:75 |
| /api/groups/{name}/merge | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:76 |
| /api/jobs/{job_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:77 |
| /api/jobs/{job_id}/logs | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:78 |
| /api/groups/{name}/runs/{run_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:79 |
| /api/intelligence/control-plane | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:80 |
| /api/models/providers | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:81 |
| /api/models/providers/configure | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:82 |
| /api/models/providers/credentials-storage | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:83 |
| /api/models/free/probe | post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:87 |
| /api/models/local/health | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:88 |
| /api/peer-network/events | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:89 |
| /api/subagents/scenarios | get | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:90 |
| /api/threads/{thread_id}/runs/{run_id}/artifacts/archive | get, post | phoenix-api | crates/phoenix-api/src/routes/parity/surfaces.rs:95 |
| /api/bots/{bot_name}/claim | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:44 |
| /api/skills/workshop/distill | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:45 |
| /api/skills/tiers/quarantine | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:46 |
| /api/threads/{thread_id}/runs/regenerate/prepare | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:47 |
| /api/threads/{thread_id}/runs/edit-regenerate/prepare | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:51 |
| /api/threads/{thread_id}/browser/navigate | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:55 |
| /api/runs/stream | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:59 |
| /api/runs/wait | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:60 |
| /api/v1/auth/oauth/{provider} | get | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:61 |
| /api/v1/auth/callback/{provider} | get | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:62 |
| /api/models/free/catalog | get | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:63 |
| /api/side-effects/{tool_call_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:64 |
| /api/compat/openai/chat/completions | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:65 |
| /api/swarms/{swarm_id}/run-async | post | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:66 |
| /api/swarms/{swarm_id}/tasks/{task_id} | get | phoenix-api | crates/phoenix-api/src/routes/parity/tail.rs:67 |
| /api/workflows/{workflow_id}/runs | post | phoenix-api | crates/phoenix-api/src/routes/parity/workflows_ext.rs:45 |
| /api/workflows/runs/{run_id}/replan | post | phoenix-api | crates/phoenix-api/src/routes/parity/workflows_ext.rs:46 |
| /api/peers | get, post | phoenix-api | crates/phoenix-api/src/routes/peers.rs:22 |
| /api/peers/invites | post | phoenix-api | crates/phoenix-api/src/routes/peers.rs:23 |
| /api/peers/invites/accept | post | phoenix-api | crates/phoenix-api/src/routes/peers.rs:24 |
| /api/peers/{peer_id}/pairing | delete, get, post | phoenix-api | crates/phoenix-api/src/routes/peers.rs:25 |
| /api/peers/receipts | get, post | phoenix-api | crates/phoenix-api/src/routes/peers.rs:29 |
| /api/plan-mode/mode | get, post | phoenix-api | crates/phoenix-api/src/routes/plan_mode.rs:32 |
| /api/plan-mode/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/plan_mode.rs:36 |
| /api/plan-mode/dispatch | post | phoenix-api | crates/phoenix-api/src/routes/plan_mode.rs:37 |
| /api/plan-mode/interview/questions | post | phoenix-api | crates/phoenix-api/src/routes/plan_mode.rs:38 |
| /api/plan-mode/interview/review | post | phoenix-api | crates/phoenix-api/src/routes/plan_mode.rs:42 |
| /api/policy/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/policy.rs:25 |
| /api/policy/policies | get, post | phoenix-api | crates/phoenix-api/src/routes/policy.rs:26 |
| /api/policy/policies/{policy_id} | delete | phoenix-api | crates/phoenix-api/src/routes/policy.rs:27 |
| /api/policy/approvals | get, post | phoenix-api | crates/phoenix-api/src/routes/policy.rs:28 |
| /api/policy/approvals/{request_id}/decide | post | phoenix-api | crates/phoenix-api/src/routes/policy.rs:32 |
| /api/proactive/signals | get, post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:23 |
| /api/proactive/signals/{id}/retry | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:27 |
| /api/proactive/signals/{id}/events | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:28 |
| /api/proactive/notifications/preferences | get, put | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:29 |
| /api/proactive/notifications/receipts | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:33 |
| /api/proactive/candidates | get, post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:37 |
| /api/proactive/candidates/{id} | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:38 |
| /api/proactive/candidates/{id}/events | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:39 |
| /api/proactive/candidates/{id}/outcomes | get, post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:40 |
| /api/proactive/candidates/{id}/promote | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:44 |
| /api/proactive/candidates/{id}/promote/plan | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:45 |
| /api/proactive/candidates/{id}/plan/approve | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:49 |
| /api/proactive/candidates/{id}/plan/digest | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:53 |
| /api/proactive/candidates/{id}/plan/activate | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:57 |
| /api/proactive/goals/{id}/events | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:61 |
| /api/proactive/metrics | get | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:62 |
| /api/proactive/candidates/{id}/accept | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:63 |
| /api/proactive/candidates/{id}/dismiss | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:64 |
| /api/proactive/candidates/{id}/snooze | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:65 |
| /api/proactive/candidates/{id}/unsnooze | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:66 |
| /api/proactive/candidates/{id}/complete | post | phoenix-api | crates/phoenix-api/src/routes/proactive.rs:67 |
| /api/projects/{project_id}/instructions | get, post | phoenix-api | crates/phoenix-api/src/routes/project_instructions.rs:20 |
| /api/projects/{project_id}/instruction-threads | get, post | phoenix-api | crates/phoenix-api/src/routes/project_instructions.rs:24 |
| /api/projects/{project_id}/instruction-threads/{thread_id}/detach | post | phoenix-api | crates/phoenix-api/src/routes/project_instructions.rs:28 |
| /api/projects | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:85 |
| /api/projects/{project_id} | delete, get, patch | phoenix-api | crates/phoenix-api/src/routes/projects.rs:86 |
| /api/projects/{project_id}/archive | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:92 |
| /api/projects/{project_id}/restore | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:93 |
| /api/projects/{project_id}/threads | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:94 |
| /api/projects/{project_id}/agents | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:95 |
| /api/projects/{project_id}/agents/{agent} | delete | phoenix-api | crates/phoenix-api/src/routes/projects.rs:99 |
| /api/projects/{project_id}/collaboration | get, patch | phoenix-api | crates/phoenix-api/src/routes/projects.rs:103 |
| /api/projects/{project_id}/join | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:107 |
| /api/projects/{project_id}/leave | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:108 |
| /api/projects/{project_id}/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:109 |
| /api/projects/{project_id}/presence | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:110 |
| /api/projects/{project_id}/crew | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:111 |
| /api/projects/{project_id}/state | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:112 |
| /api/projects/{project_id}/constitution | get, put | phoenix-api | crates/phoenix-api/src/routes/projects.rs:113 |
| /api/projects/{project_id}/context | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:117 |
| /api/projects/{project_id}/decisions | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:118 |
| /api/projects/{project_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:122 |
| /api/projects/{project_id}/goals | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:123 |
| /api/projects/{project_id}/goals/{goal_id} | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:127 |
| /api/projects/{project_id}/goals/{goal_id}/nodes/{node_id}/status | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:128 |
| /api/projects/{project_id}/goals/{goal_id}/subgoals | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:132 |
| /api/projects/{project_id}/approvals | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:136 |
| /api/projects/{project_id}/approvals/{approval_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:137 |
| /api/projects/{project_id}/locks | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:141 |
| /api/projects/{project_id}/locks/{lock_id} | delete | phoenix-api | crates/phoenix-api/src/routes/projects.rs:145 |
| /api/projects/{project_id}/lock-requests | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:149 |
| /api/projects/{project_id}/lock-requests/{request_id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:153 |
| /api/projects/{project_id}/handoffs | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:157 |
| /api/projects/{project_id}/handoffs/{handoff_id}/accept | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:161 |
| /api/projects/{project_id}/epistemics/claims | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:165 |
| /api/projects/{project_id}/epistemics/claims/{claim_id}/evidence | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:169 |
| /api/projects/{project_id}/checkpoints | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:173 |
| /api/projects/{project_id}/checkpoints/{checkpoint_id}/restore | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:177 |
| /api/projects/{project_id}/conflicts | get, post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:181 |
| /api/projects/{project_id}/conflicts/detect | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:185 |
| /api/projects/{project_id}/conflicts/resolve | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:189 |
| /api/projects/{project_id}/phase | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:193 |
| /api/projects/{project_id}/completion-check | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:194 |
| /api/projects/{project_id}/benchmarks/leaderboard | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:198 |
| /api/projects/{project_id}/canary/probe | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:202 |
| /api/projects/{project_id}/trajectories | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:206 |
| /api/projects/{project_id}/trajectories/{goal_id} | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:210 |
| /api/projects/{project_id}/trajectories/{goal_id}/step | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:214 |
| /api/projects/{project_id}/trajectories/{goal_id}/replay | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:218 |
| /api/projects/{project_id}/war-room | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:222 |
| /api/projects/{project_id}/memory | get | phoenix-api | crates/phoenix-api/src/routes/projects.rs:229 |
| /api/projects/{project_id}/memory/compact | post | phoenix-api | crates/phoenix-api/src/routes/projects.rs:230 |
| /api/quality/plan | post | phoenix-api | crates/phoenix-api/src/routes/quality.rs:27 |
| /api/quality/grounding | post | phoenix-api | crates/phoenix-api/src/routes/quality.rs:28 |
| /api/quality/citations | post | phoenix-api | crates/phoenix-api/src/routes/quality.rs:29 |
| /api/quality/rubric | post | phoenix-api | crates/phoenix-api/src/routes/quality.rs:30 |
| /api/quality/decision | post | phoenix-api | crates/phoenix-api/src/routes/quality.rs:31 |
| /api/recipes | get, post | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:23 |
| /api/recipes/runs | get | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:24 |
| /api/recipes/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:25 |
| /api/recipes/{name} | get | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:26 |
| /api/recipes/{name}/validate | get | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:27 |
| /api/recipes/{name}/plan | get | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:28 |
| /api/recipes/{name}/render | get | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:29 |
| /api/recipes/{name}/run | post | phoenix-api | crates/phoenix-api/src/routes/recipes.rs:30 |
| /api/repair/handoffs | get | phoenix-api | crates/phoenix-api/src/routes/repair.rs:26 |
| /api/repair/handoffs/{id}/resolve | post | phoenix-api | crates/phoenix-api/src/routes/repair.rs:27 |
| /api/repair/attempts | get | phoenix-api | crates/phoenix-api/src/routes/repair.rs:31 |
| /api/repair/classify | post | phoenix-api | crates/phoenix-api/src/routes/repair.rs:32 |
| /api/repo-map | get | phoenix-api | crates/phoenix-api/src/routes/repo_map.rs:19 |
| /api/repo-twin/preview | post | phoenix-api | crates/phoenix-api/src/routes/repo_twin.rs:20 |
| /api/self/status | get | phoenix-api | crates/phoenix-api/src/routes/self_status.rs:25 |
| /api/threads/{thread_id}/scorecards | get | phoenix-api | crates/phoenix-api/src/routes/self_status.rs:26 |
| /api/sessions/peers | get | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:29 |
| /api/sessions/peers | post | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:30 |
| /api/sessions/peers/{name} | delete | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:31 |
| /api/sessions/messages | get | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:32 |
| /api/sessions/messages/{message_id}/decision | post | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:33 |
| /api/sessions/modes | get | phoenix-api | crates/phoenix-api/src/routes/sessions.rs:37 |
| /api/skills | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:25 |
| /api/skills/reload | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:26 |
| /api/skills/curator | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:27 |
| /api/skills/curator/run | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:28 |
| /api/skills/graph | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:29 |
| /api/skills/install | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:30 |
| /api/skills/install/upload | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:31 |
| /api/skills/proposals | get, post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:32 |
| /api/skills/proposals/{proposal_id}/approve | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:36 |
| /api/skills/proposals/{proposal_id}/reject | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:40 |
| /api/skills/retrieve | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:44 |
| /api/skills/tiers | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:45 |
| /api/skills/tiers/quarantine | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:46 |
| /api/skills/tiers/{skill_name}/loadable | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:47 |
| /api/skills/tiers/{skill_name}/graduate | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:48 |
| /api/skills/usage | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:49 |
| /api/skills/custom | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:50 |
| /api/skills/custom/{skill_name} | delete, get, put | phoenix-api | crates/phoenix-api/src/routes/skills.rs:51 |
| /api/skills/custom/{skill_name}/export | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:55 |
| /api/skills/custom/{skill_name}/export-manifest | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:56 |
| /api/skills/custom/{skill_name}/history | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:60 |
| /api/skills/custom/{skill_name}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:64 |
| /api/skills/workshop/evolution | get, post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:68 |
| /api/skills/workshop/evolution/{proposal_id} | get | phoenix-api | crates/phoenix-api/src/routes/skills.rs:72 |
| /api/skills/workshop/evolution/{proposal_id}/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:76 |
| /api/skills/workshop/evolution/{proposal_id}/promote | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:80 |
| /api/skills/workshop/evolution/{proposal_id}/rollback | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:84 |
| /api/skills/workshop/distil | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:88 |
| /api/skills/workshop/publish | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:89 |
| /api/skills/{skill_name} | get, put | phoenix-api | crates/phoenix-api/src/routes/skills.rs:90 |
| /api/skills/{skill_name}/pin | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:91 |
| /api/skills/{skill_name}/restore | post | phoenix-api | crates/phoenix-api/src/routes/skills.rs:92 |
| /api/threads/{thread_id}/subagent-batches | get, post | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:47 |
| /api/threads/{thread_id}/subagent-batches/{batch_id} | get | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:51 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/items | get | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:55 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/pause | post | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:59 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:63 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:67 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/items/{item_id}/retry | post | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:71 |
| /api/threads/{thread_id}/subagent-batches/{batch_id}/results.jsonl | get | phoenix-api | crates/phoenix-api/src/routes/subagent_batches.rs:75 |
| /api/supervision/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:39 |
| /api/supervision/fleet | get | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:40 |
| /api/supervision/observation | get | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:41 |
| /api/supervision/anomalies | get | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:42 |
| /api/supervision/recover | post | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:43 |
| /api/supervision/adopt | post | phoenix-api | crates/phoenix-api/src/routes/supervision.rs:44 |
| /api/teams/roster | get | phoenix-api | crates/phoenix-api/src/routes/teams.rs:19 |
| /api/teams/{swarm_id} | get | phoenix-api | crates/phoenix-api/src/routes/teams.rs:20 |
| /api/teams/{swarm_id}/report.md | get | phoenix-api | crates/phoenix-api/src/routes/teams.rs:21 |
| /api/teams/{swarm_id}/roster | get | phoenix-api | crates/phoenix-api/src/routes/teams.rs:22 |
| /api/threads/search | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:81 |
| /api/threads/search/content | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:82 |
| /api/threads/{thread_id} | delete, get, patch | phoenix-api | crates/phoenix-api/src/routes/threads.rs:83 |
| /api/threads/{thread_id}/state | get, post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:87 |
| /api/threads/{thread_id}/history | get, post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:91 |
| /api/threads/{thread_id}/move | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:95 |
| /api/threads/{thread_id}/messages/page | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:96 |
| /api/threads/{thread_id}/goal | delete, get, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:97 |
| /api/threads/{thread_id}/compact | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:101 |
| /api/threads/{thread_id}/branches | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:102 |
| /api/threads/{thread_id}/undo | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:103 |
| /api/threads/{thread_id}/token-usage | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:104 |
| /api/threads/{thread_id}/export | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:105 |
| /api/threads/{thread_id}/network-waits | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:106 |
| /api/threads/{thread_id}/scheduled-tasks | get, post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:107 |
| /api/threads/{thread_id}/suggestions | get, post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:111 |
| /api/threads/{thread_id}/artifacts/{path} | get, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:115 |
| /api/threads/{thread_id}/runs/page | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:119 |
| /api/threads/{thread_id}/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:120 |
| /api/threads/{thread_id}/runs/{run_id}/messages | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:124 |
| /api/runs/{run_id}/feedback | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:128 |
| /api/threads/{thread_id}/runs/{run_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:129 |
| /api/threads/{thread_id}/runs/{run_id}/events/summary | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:133 |
| /api/threads/{thread_id}/runs/{run_id}/usage | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:137 |
| /api/threads/{thread_id}/runs/{run_id}/verification | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:141 |
| /api/threads/{thread_id}/runs/{run_id}/verification/recheck | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:145 |
| /api/threads/{thread_id}/runs/{run_id}/workspace-changes | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:149 |
| /api/threads/{thread_id}/runs/{run_id}/join | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:153 |
| /api/threads/{thread_id}/runs/{run_id}/feedback | delete, get, post, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:154 |
| /api/threads/{thread_id}/runs/{run_id}/feedback/{feedback_id} | delete | phoenix-api | crates/phoenix-api/src/routes/threads.rs:161 |
| /api/threads/{thread_id}/runs/{run_id}/feedback/stats | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:165 |
| /api/threads/{thread_id}/agent-messages/inbox | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:169 |
| /api/threads/{thread_id}/agent-messages/messages | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:173 |
| /api/threads/{thread_id}/agent-messages/register | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:177 |
| /api/threads/{thread_id}/agent-messages/roster | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:181 |
| /api/threads/{thread_id}/agent-messages/{agent_name}/status | patch, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:185 |
| /api/threads/{thread_id}/uploads | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:189 |
| /api/threads/{thread_id}/uploads/limits | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:190 |
| /api/threads/{thread_id}/uploads/list | get | phoenix-api | crates/phoenix-api/src/routes/threads.rs:194 |
| /api/threads/{thread_id}/uploads/{filename} | delete | phoenix-api | crates/phoenix-api/src/routes/threads.rs:195 |
| /api/threads/{thread_id}/mode | get, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:199 |
| /api/threads/{thread_id}/name | get, put | phoenix-api | crates/phoenix-api/src/routes/threads.rs:200 |
| /api/threads/{thread_id}/fork | post | phoenix-api | crates/phoenix-api/src/routes/threads.rs:201 |
| /api/tools/permissions | get, post | phoenix-api | crates/phoenix-api/src/routes/tool_permissions.rs:27 |
| /api/tools/permissions/{capability} | delete | phoenix-api | crates/phoenix-api/src/routes/tool_permissions.rs:28 |
| /api/usage/dashboard | get | phoenix-api | crates/phoenix-api/src/routes/usage.rs:23 |
| /api/multimodal/voice/session | post | phoenix-api | crates/phoenix-api/src/routes/voice_session.rs:109 |
| /api/war-rooms | get, post | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:27 |
| /api/war-rooms/analytics | get | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:30 |
| /api/war-rooms/trigger-policy | get | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:31 |
| /api/war-rooms/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:32 |
| /api/war-rooms/{room_id} | get | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:33 |
| /api/war-rooms/{room_id}/contributions | post | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:34 |
| /api/war-rooms/{room_id}/transcript | get | phoenix-api | crates/phoenix-api/src/routes/war_rooms.rs:35 |
| /api/webhooks/github | post | phoenix-api | crates/phoenix-api/src/routes/webhooks.rs:27 |
| /api/workflows | get, post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:25 |
| /api/workflows/runs | get, post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:26 |
| /api/workflows/triggers | get, post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:27 |
| /api/workflows/triggers/due | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:31 |
| /api/workflows/quarantine | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:32 |
| /api/workflows/system/durability | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:33 |
| /api/workflows/system/executors | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:34 |
| /api/workflows/system/registries | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:35 |
| /api/workflows/dynamic/execute | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:36 |
| /api/workflows/dynamic/perceive | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:37 |
| /api/workflows/hydrate | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:38 |
| /api/workflows/simulate | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:39 |
| /api/workflows/turns | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:40 |
| /api/workflows/{workflow_id} | delete, get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:42 |
| /api/workflows/{workflow_id}/plans | get, post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:46 |
| /api/workflows/{workflow_id}/plans/{version}/diff | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:50 |
| /api/workflows/runs/{run_id} | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:55 |
| /api/workflows/runs/{run_id}/step | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:56 |
| /api/workflows/runs/{run_id}/resume | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:57 |
| /api/workflows/runs/{run_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:58 |
| /api/workflows/runs/{run_id}/suspend | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:59 |
| /api/workflows/runs/{run_id}/signals | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:60 |
| /api/workflows/runs/{run_id}/sweep-waits | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:61 |
| /api/workflows/runs/{run_id}/compensate | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:65 |
| /api/workflows/runs/{run_id}/recover | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:69 |
| /api/workflows/runs/{run_id}/replay | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:70 |
| /api/workflows/runs/{run_id}/fork | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:71 |
| /api/workflows/runs/{run_id}/patch | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:72 |
| /api/workflows/runs/{run_id}/drift | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:73 |
| /api/workflows/runs/{run_id}/report | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:74 |
| /api/workflows/runs/{run_id}/history | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:75 |
| /api/workflows/runs/{run_id}/events | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:76 |
| /api/workflows/runs/{run_id}/events/durable | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:77 |
| /api/workflows/runs/{run_id}/approvals/{node_id} | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:81 |
| /api/workflows/runs/{run_id}/project | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:85 |
| /api/workflows/runs/{run_id}/worktrees | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:86 |
| /api/workflows/runs/{run_id}/worktrees/{node_id}/release | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:90 |
| /api/workflows/triggers/{trigger_id} | delete, get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:95 |
| /api/workflows/triggers/{trigger_id}/arm | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:99 |
| /api/workflows/triggers/{trigger_id}/disarm | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:103 |
| /api/workflows/triggers/{trigger_id}/fire | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:107 |
| /api/workflows/quarantine/{record_id} | get | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:112 |
| /api/workflows/quarantine/{record_id}/discard | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:113 |
| /api/workflows/quarantine/{record_id}/replay | post | phoenix-api | crates/phoenix-api/src/routes/workflows.rs:117 |
| /api/swarms/restart-recovery | get | phoenix-api | crates/phoenix-api/src/routes/workforce_restart_recovery.rs:54 |
| /api/swarms/{swarm_id}/restart-recovery/resume | post | phoenix-api | crates/phoenix-api/src/routes/workforce_restart_recovery.rs:58 |
| /api/swarms/{swarm_id}/restart-recovery/abandon | post | phoenix-api | crates/phoenix-api/src/routes/workforce_restart_recovery.rs:62 |
| /api/bots/{bot_id}/capabilities | get, put | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:30 |
| /api/bots/{bot_id}/subagent-preset | get, put | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:34 |
| /api/bots/{bot_id}/model-config | delete, get, put | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:38 |
| /api/bots/{bot_id}/model-config/preview | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:44 |
| /api/bots/{bot_id}/routines | get, post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:48 |
| /api/bots/{bot_id}/routines/{routine_name} | delete | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:52 |
| /api/bots/{bot_id}/mode | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:56 |
| /api/bots/{bot_id}/performance | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:57 |
| /api/bots/{bot_id}/groups | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:58 |
| /api/bots/{bot_id}/companies | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:59 |
| /api/bots/{bot_id}/projects | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:60 |
| /api/bots/{bot_id}/working | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:61 |
| /api/bots/{bot_id}/smoke | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:62 |
| /api/bots/{bot_id}/escalate | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:63 |
| /api/bots/{bot_id}/evolve | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:64 |
| /api/bots/{bot_id}/ensure | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:65 |
| /api/bots/{bot_id}/clone | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:66 |
| /api/bots/{bot_id}/clone-engine | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:67 |
| /api/bots/{bot_id}/match | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:68 |
| /api/bots/{bot_id}/route-task | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:69 |
| /api/bots/{bot_id}/record-task | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:70 |
| /api/bots/{bot_id}/workflow | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:71 |
| /api/bots/{bot_id}/soul/backfill | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:72 |
| /api/bots/{bot_id}/handoff | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:73 |
| /api/bots/{bot_id}/chat | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:74 |
| /api/bots/{bot_id}/dm-schema | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:75 |
| /api/bots/departments | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:77 |
| /api/bots/events | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:78 |
| /api/bots/health/overview | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:79 |
| /api/bots/organization-chart | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:80 |
| /api/bots/generate-org | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:81 |
| /api/bots/quality-gate/verify | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:82 |
| /api/bots/select | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:86 |
| /api/bots/templates | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:87 |
| /api/bots/work-discovery/match | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:88 |
| /api/swarms/{swarm_id}/expand | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:93 |
| /api/swarms/{swarm_id}/replan | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:94 |
| /api/swarms/{swarm_id}/step | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:95 |
| /api/swarms/{swarm_id}/consensus | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:96 |
| /api/swarms/recovery | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:97 |
| /api/swarms/recovery/{goal_id} | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:98 |
| /api/swarms/supervise | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:99 |
| /api/swarms/{swarm_id}/incidents | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:100 |
| /api/swarms/{swarm_id}/leader | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:101 |
| /api/swarms/{swarm_id}/memory | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:102 |
| /api/swarms/{swarm_id}/metrics | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:103 |
| /api/swarms/{swarm_id}/events/stream | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:104 |
| /api/swarms/governor/status | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:108 |
| /api/swarms/evaluate | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:109 |
| /api/swarms/{swarm_id}/tasks/{task_id}/claim | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:110 |
| /api/swarms/{swarm_id}/tasks/{task_id}/complete | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:114 |
| /api/subagents | get, post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:119 |
| /api/subagents/{name} | delete, get, put | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:120 |
| /api/subagents/plan | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:126 |
| /api/subagents/control | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:127 |
| /api/subagents/control/adopt | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:128 |
| /api/subagents/control/promote | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:129 |
| /api/subagents/control/spawn | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:130 |
| /api/subagents/control/{subagent_id} | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:131 |
| /api/subagents/control/{subagent_id}/cancel | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:132 |
| /api/subagents/control/{subagent_id}/checkpoint | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:136 |
| /api/subagents/control/{subagent_id}/heartbeat | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:140 |
| /api/subagents/control/{subagent_id}/replace | post | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:144 |
| /api/subagents/control/{subagent_id}/result | get | phoenix-api | crates/phoenix-api/src/routes/workforce.rs:148 |
| /api/world | get | phoenix-api | crates/phoenix-api/src/routes/world.rs:22 |
| /voice | get | phoenix-api | crates/phoenix-api/src/server.rs:142 |
| /work | get | phoenix-api | crates/phoenix-api/src/server.rs:183 |
| /api/bots | get, post | phoenix-api | crates/phoenix-api/src/workforce.rs:33 |
| /api/workers | get | phoenix-api | crates/phoenix-api/src/workforce.rs:34 |
| /api/bots/doctor | get | phoenix-api | crates/phoenix-api/src/workforce.rs:35 |
| /api/bots/kill-switch | get, post | phoenix-api | crates/phoenix-api/src/workforce.rs:36 |
| /api/bots/{bot_id} | get, patch | phoenix-api | crates/phoenix-api/src/workforce.rs:40 |
| /api/bots/{bot_id}/state | post | phoenix-api | crates/phoenix-api/src/workforce.rs:41 |
| /api/bots/{bot_id}/pause | post | phoenix-api | crates/phoenix-api/src/workforce.rs:42 |
| /api/bots/{bot_id}/resume | post | phoenix-api | crates/phoenix-api/src/workforce.rs:43 |
| /api/bots/{bot_id}/heartbeat | post | phoenix-api | crates/phoenix-api/src/workforce.rs:44 |
| /api/bots/{bot_id}/events | get | phoenix-api | crates/phoenix-api/src/workforce.rs:45 |
| /api/bots/{bot_id}/template | get | phoenix-api | crates/phoenix-api/src/workforce.rs:46 |
| /api/bots/template/import | post | phoenix-api | crates/phoenix-api/src/workforce.rs:47 |
| /api/bots/{bot_id}/profile/revisions | get | phoenix-api | crates/phoenix-api/src/workforce.rs:48 |
| /api/bots/{bot_id}/profile/proposals | get, post | phoenix-api | crates/phoenix-api/src/workforce.rs:52 |
| /api/bots/{bot_id}/profile/proposals/{proposal_id}/review | post | phoenix-api | crates/phoenix-api/src/workforce.rs:56 |
| /api/bots/{bot_id}/profile/rollback | post | phoenix-api | crates/phoenix-api/src/workforce.rs:60 |
| /api/bots/{bot_id}/dm | post | phoenix-api | crates/phoenix-api/src/workforce.rs:64 |
| /api/bots/{bot_id}/inbox | get | phoenix-api | crates/phoenix-api/src/workforce.rs:65 |
| /api/bots/{bot_id}/inbox/{message_id}/read | post | phoenix-api | crates/phoenix-api/src/workforce.rs:66 |
| /api/bots/{bot_id}/inbox/{message_id}/ack | post | phoenix-api | crates/phoenix-api/src/workforce.rs:70 |
| /api/swarms | get, post | phoenix-api | crates/phoenix-api/src/workforce.rs:74 |
| /api/swarms/{swarm_id} | get | phoenix-api | crates/phoenix-api/src/workforce.rs:75 |
| /api/swarms/{swarm_id}/start | post | phoenix-api | crates/phoenix-api/src/workforce.rs:76 |
| /api/swarms/{swarm_id}/pause | post | phoenix-api | crates/phoenix-api/src/workforce.rs:77 |
| /api/swarms/{swarm_id}/resume | post | phoenix-api | crates/phoenix-api/src/workforce.rs:78 |
| /api/swarms/{swarm_id}/cancel | post | phoenix-api | crates/phoenix-api/src/workforce.rs:79 |
| /api/swarms/{swarm_id}/members | post | phoenix-api | crates/phoenix-api/src/workforce.rs:80 |
| /api/swarms/{swarm_id}/members/{bot_id} | delete | phoenix-api | crates/phoenix-api/src/workforce.rs:81 |
| /api/swarms/{swarm_id}/events | get | phoenix-api | crates/phoenix-api/src/workforce.rs:85 |
| /api/swarms/{swarm_id}/tasks/{task_id}/checkpoints | post | phoenix-api | crates/phoenix-api/src/workforce.rs:86 |
| /api/swarms/{swarm_id}/tasks/{task_id}/reassign | post | phoenix-api | crates/phoenix-api/src/workforce.rs:90 |
| /api/swarms/{swarm_id}/tasks/{task_id}/salvage | post | phoenix-api | crates/phoenix-api/src/workforce.rs:94 |
| /api/swarms/{swarm_id}/messages | get, post | phoenix-api | crates/phoenix-api/src/workforce.rs:98 |
| /api/swarms/{swarm_id}/tasks | get | phoenix-api | crates/phoenix-api/src/workforce.rs:102 |
| /api/swarms/{swarm_id}/graph | get | phoenix-api | crates/phoenix-api/src/workforce.rs:103 |
| /api/swarms/{swarm_id}/plan | get | phoenix-api | crates/phoenix-api/src/workforce.rs:104 |
| /api/swarms/{swarm_id}/plan/proposals | post | phoenix-api | crates/phoenix-api/src/workforce.rs:105 |
| /api/swarms/{swarm_id}/plan/proposals/{revision_id}/review | post | phoenix-api | crates/phoenix-api/src/workforce.rs:109 |
| /api/durable/conversations | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:21 |
| /api/durable/conversations/{id} | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:22 |
| /api/durable/conversations/{id}/submit | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:23 |
| /api/durable/conversations/{id}/configure | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:24 |
| /api/durable/conversations/{id}/reset | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:25 |
| /api/durable/conversations/{id}/compact | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:26 |
| /api/durable/conversations/{id}/abort | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:27 |
| /api/durable/conversations/{id}/watch | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:28 |
| /api/durable/conversations/{id}/events | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:29 |
| /api/durable/documents/{conversation}/{kind} | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:33 |
| /api/durable/submissions/{id} | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:34 |
| /api/durable/submissions/{id}/abort | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:35 |
| /api/durable/task-graph | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:36 |
| /api/durable/tasks/{id}/retry | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:37 |
| /api/durable/tasks/{id}/abort | post | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:38 |
| /api/durable/usage | get | phoenix-durable-api | crates/phoenix-durable-api/src/routes.rs:39 |
| /v1/traces | post | phoenix-otel-trace-websocket | crates/phoenix-otel-trace-websocket/src/lib.rs:71 |
| / | unknown | phoenix-otel-trace-websocket | crates/phoenix-otel-trace-websocket/src/lib.rs:74 |

## Public interface candidates

| Contract candidate | Source owner | Evidence |
|---|---|---|
| AcpBackend | phoenix-acp | crates/phoenix-acp/src/server.rs:84 |
| AssistantMessageEventExt | phoenix-agent-ai | crates/phoenix-agent-ai/src/event_stream.rs:16 |
| CodexHttp | phoenix-agent-ai | crates/phoenix-agent-ai/src/oauth/mod.rs:55 |
| CodexLoginUi | phoenix-agent-ai | crates/phoenix-agent-ai/src/oauth/openai_codex.rs:47 |
| ProviderHttp | phoenix-agent-ai | crates/phoenix-agent-ai/src/oauth/provider_http.rs:43 |
| OAuthLoginUi | phoenix-agent-ai | crates/phoenix-agent-ai/src/oauth/types.rs:17 |
| Provider | phoenix-agent-ai | crates/phoenix-agent-ai/src/registry.rs:11 |
| ModelExt | phoenix-agent-ai | crates/phoenix-agent-ai/src/types.rs:127 |
| MessageExt | phoenix-agent-ai | crates/phoenix-agent-ai/src/types.rs:180 |
| InferenceRequestPreparer | phoenix-agent-engine | crates/phoenix-agent-engine/src/inference.rs:35 |
| InferenceEffect | phoenix-agent-engine | crates/phoenix-agent-engine/src/inference.rs:72 |
| MachineSession | phoenix-agent-engine | crates/phoenix-agent-engine/src/machine.rs:19 |
| SessionLoader | phoenix-agent-engine | crates/phoenix-agent-engine/src/machine.rs:29 |
| EffectHandler | phoenix-agent-engine | crates/phoenix-agent-engine/src/machine.rs:35 |
| EffectUsage | phoenix-agent-engine | crates/phoenix-agent-engine/src/machine.rs:39 |
| Operation | phoenix-agent-engine | crates/phoenix-agent-engine/src/operation.rs:91 |
| Inference | phoenix-agent-engine | crates/phoenix-agent-engine/src/operation.rs:160 |
| MachineEffect | phoenix-agent-engine | crates/phoenix-agent-engine/src/operation.rs:224 |
| SubagentRunner | phoenix-agent-engine | crates/phoenix-agent-engine/src/subagent.rs:40 |
| ToolProvider | phoenix-agent-engine | crates/phoenix-agent-engine/src/tool.rs:125 |
| AgentGraphStore | phoenix-agent-graph-store | crates/phoenix-agent-graph-store/src/store.rs:16 |
| ModelStream | phoenix-agent-runtime | crates/phoenix-agent-runtime/src/stream.rs:195 |
| AgentTool | phoenix-agent-runtime | crates/phoenix-agent-runtime/src/types.rs:520 |
| RequestLogger | phoenix-agent-sdk | crates/phoenix-agent-sdk/src/bindings.rs:153 |
| ObservabilityHook | phoenix-agent-sdk | crates/phoenix-agent-sdk/src/observability.rs:27 |
| TelemetrySink | phoenix-agent-telemetry | crates/phoenix-agent-telemetry/src/sink.rs:27 |
| AutocompleteProvider | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/autocomplete.rs:58 |
| ClientAuthCommands | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/client_auth.rs:18 |
| ClientSettings | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/client_settings.rs:8 |
| InteractionTelemetry | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/interactive.rs:122 |
| OnboardingSink | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/interactive/onboarding.rs:11 |
| Component | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/lib.rs:153 |
| ProviderAuthCommands | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/provider_auth.rs:86 |
| SessionStream | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/session.rs:76 |
| TracesCommands | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/traces.rs:382 |
| UpdateCommands | phoenix-agent-terminal-ui | crates/phoenix-agent-terminal-ui/src/update_command.rs:18 |
| TransportStream | phoenix-agent-types | crates/phoenix-agent-types/src/platform/transport.rs:16 |
| AsyncReadHalf | phoenix-agent-types | crates/phoenix-agent-types/src/platform/transport.rs:21 |
| AsyncWriteHalf | phoenix-agent-types | crates/phoenix-agent-types/src/platform/transport.rs:25 |
| TransportListener | phoenix-agent-types | crates/phoenix-agent-types/src/platform/transport.rs:41 |
| BlockingTransportStream | phoenix-agent-types | crates/phoenix-agent-types/src/platform/transport.rs:315 |
| ApprovalReviewer | phoenix-agent | crates/phoenix-agent/src/approvals.rs:35 |
| BotBehaviorMode | phoenix-agent | crates/phoenix-agent/src/bot_modes.rs:20 |
| DelegationProvider | phoenix-agent | crates/phoenix-agent/src/delegation.rs:237 |
| AgentMiddleware | phoenix-agent | crates/phoenix-agent/src/middleware.rs:44 |
| SelfHealDetector | phoenix-agent | crates/phoenix-agent/src/selfheal/mod.rs:80 |
| PatchFs | phoenix-apply-patch | crates/phoenix-apply-patch/src/lib.rs:31 |
| OrCancelExt | phoenix-async-utils | crates/phoenix-async-utils/src/lib.rs:16 |
| AttachmentStore | phoenix-attachment-store | crates/phoenix-attachment-store/src/lib.rs:39 |
| AutomationExecutor | phoenix-automations | crates/phoenix-automations/src/service.rs:177 |
| Provider | phoenix-brain-agent | crates/phoenix-brain-agent/src/provider/trait.rs:19 |
| RetryableError | phoenix-brain-agent | crates/phoenix-brain-agent/src/shim/utils/retry.rs:10 |
| PushShellCommand | phoenix-brain-agent | crates/phoenix-brain-agent/src/shim/utils/shell.rs:167 |
| Tool | phoenix-brain-agent | crates/phoenix-brain-agent/src/tools/trait.rs:422 |
| ChannelAdapter | phoenix-channels | crates/phoenix-channels/src/manager.rs:198 |
| CognitionLlm | phoenix-cognition | crates/phoenix-cognition/src/graph/graph.rs:28 |
| CompactionInput | phoenix-context-management | crates/phoenix-context-management/src/lib.rs:35 |
| CompactionOutput | phoenix-context-management | crates/phoenix-context-management/src/lib.rs:44 |
| CompactionModel | phoenix-context-management | crates/phoenix-context-management/src/model.rs:13 |
| TokenEstimator | phoenix-context-management | crates/phoenix-context-management/src/model.rs:23 |
| EventSink | phoenix-core | crates/phoenix-core/src/lib.rs:50 |
| ModelClient | phoenix-durable-agent | crates/phoenix-durable-agent/src/model.rs:54 |
| Clock | phoenix-durable-core | crates/phoenix-durable-core/src/clock.rs:10 |
| ExecutionEnv | phoenix-durable-core | crates/phoenix-durable-core/src/env.rs:22 |
| EnvFactory | phoenix-durable-core | crates/phoenix-durable-core/src/env.rs:76 |
| ReportListener | phoenix-durable-core | crates/phoenix-durable-core/src/harness.rs:216 |
| WakeSink | phoenix-durable-core | crates/phoenix-durable-core/src/harness.rs:227 |
| DurableRuntime | phoenix-durable-core | crates/phoenix-durable-core/src/registry.rs:74 |
| StorageBackend | phoenix-durable-core | crates/phoenix-durable-core/src/storage.rs:92 |
| Environment | phoenix-environments | crates/phoenix-environments/src/lib.rs:111 |
| RecallModel | phoenix-evals | crates/phoenix-evals/src/compaction.rs:117 |
| EventSink | phoenix-events | crates/phoenix-events/src/log.rs:212 |
| Judge | phoenix-evolution | crates/phoenix-evolution/src/fitness.rs:84 |
| CandidateSource | phoenix-evolution | crates/phoenix-evolution/src/generator.rs:189 |
| SessionReporter | phoenix-file-search | crates/phoenix-file-search/src/lib.rs:146 |
| Reporter | phoenix-file-search | crates/phoenix-file-search/src/lib.rs:230 |
| PlatformAdapter | phoenix-gateway | crates/phoenix-gateway/src/adapter.rs:150 |
| GraphLlm | phoenix-graphrag | crates/phoenix-graphrag/src/extract.rs:23 |
| KnowledgeExtractor | phoenix-graphrag | crates/phoenix-graphrag/src/extract.rs:30 |
| Proposer | phoenix-harness | crates/phoenix-harness/src/proposer.rs:65 |
| TaskJudge | phoenix-harness | crates/phoenix-harness/src/rubric_judge.rs:19 |
| Substrate | phoenix-harness | crates/phoenix-harness/src/spec.rs:415 |
| BenchmarkAdapter | phoenix-harness | crates/phoenix-harness/src/spec.rs:448 |
| HttpTransport | phoenix-http-client | crates/phoenix-http-client/src/transport.rs:36 |
| KeyringStore | phoenix-keyring-store | crates/phoenix-keyring-store/src/lib.rs:68 |
| RuntimeBackend | phoenix-lane | crates/phoenix-lane/src/runtime.rs:95 |
| ShellRunner | phoenix-letta | crates/phoenix-letta/src/commands.rs:230 |
| FileReader | phoenix-letta | crates/phoenix-letta/src/commands.rs:254 |
| SubprocessExt | phoenix-mcp-servers | crates/phoenix-mcp-servers/src/subprocess.rs:7 |
| McpTaskNotificationRuntime | phoenix-mcp | crates/phoenix-mcp/src/tasks.rs:38 |
| McpTaskDriver | phoenix-mcp | crates/phoenix-mcp/src/tasks.rs:212 |
| McpTaskToolCaller | phoenix-mcp | crates/phoenix-mcp/src/tasks.rs:243 |
| PluginBackend | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:55 |
| Store | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:79 |
| MemoryKindMarker | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:96 |
| Retriever | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:103 |
| Embedder | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:113 |
| Lifecycle | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:120 |
| MemoryPlugin | phoenix-memory-system | crates/phoenix-memory/advanced-source/core/traits.rs:136 |
| BloomEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/bloom/encoder.rs:4 |
| CacheEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/cache/encoder.rs:4 |
| DocumentChunkEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/document_chunk/encoder.rs:4 |
| FilesystemMemfsEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/filesystem_memfs/encoder.rs:4 |
| GraphEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/graph/encoder.rs:4 |
| KeyValueEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/key_value/encoder.rs:4 |
| ProvenanceTraceEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/provenance_trace/encoder.rs:4 |
| ReplayBufferEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/replay_buffer/encoder.rs:4 |
| SymbolicEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/symbolic/encoder.rs:4 |
| TriTemporalEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/tri_temporal/encoder.rs:4 |
| VectorEncoderTrait | phoenix-memory-system | crates/phoenix-memory/advanced-source/representations/vector/encoder.rs:4 |
| Summarizer | phoenix-memory | crates/phoenix-memory/src/cognition/summarize.rs:51 |
| MemoryServiceBinding | phoenix-memory | crates/phoenix-memory/src/plugins/plugin.rs:264 |
| Reranker | phoenix-memory | crates/phoenix-memory/src/retrieval/retrieval.rs:96 |
| CaptureSink | phoenix-models | crates/phoenix-models/src/capture.rs:65 |
| Embedder | phoenix-models | crates/phoenix-models/src/embeddings.rs:35 |
| ChatProvider | phoenix-models | crates/phoenix-models/src/provider.rs:10 |
| UsageSink | phoenix-models | crates/phoenix-models/src/provider.rs:61 |
| RouterProvider | phoenix-models | crates/phoenix-models/src/router.rs:1059 |
| TaskEvidenceCollector | phoenix-orchestrator | crates/phoenix-orchestrator/src/acceptance.rs:33 |
| GuardianReviewer | phoenix-orchestrator | crates/phoenix-orchestrator/src/guardian.rs:30 |
| ApprovalReviewer | phoenix-orchestrator | crates/phoenix-orchestrator/src/guardian.rs:70 |
| TaskExecutor | phoenix-orchestrator | crates/phoenix-orchestrator/src/lib.rs:145 |
| TaskVerifier | phoenix-orchestrator | crates/phoenix-orchestrator/src/lib.rs:155 |
| ModelHook | phoenix-pipeline | crates/phoenix-pipeline/src/registry.rs:15 |
| ToolHook | phoenix-pipeline | crates/phoenix-pipeline/src/registry.rs:25 |
| LifecycleHook | phoenix-pipeline | crates/phoenix-pipeline/src/registry.rs:35 |
| ContextBackend | phoenix-plugin-sdk | crates/phoenix-plugin-sdk/src/context.rs:17 |
| PhoenixTool | phoenix-plugin-sdk | crates/phoenix-plugin-sdk/src/plugin.rs:14 |
| PhoenixPlugin | phoenix-plugin-sdk | crates/phoenix-plugin-sdk/src/plugin.rs:38 |
| PluginFactory | phoenix-plugin-sdk | crates/phoenix-plugin-sdk/src/plugin.rs:59 |
| Provider | phoenix-plugins | crates/phoenix-plugins/src/capability_registry.rs:34 |
| PluginTransport | phoenix-plugins | crates/phoenix-plugins/src/host.rs:103 |
| ProviderDescriptor | phoenix-provider-types | crates/phoenix-provider-types/src/base.rs:344 |
| Provider | phoenix-provider-types | crates/phoenix-provider-types/src/base.rs:532 |
| MaybeSend | phoenix-provider-types | crates/phoenix-provider-types/src/maybe_send.rs:9 |
| MaybeSend | phoenix-provider-types | crates/phoenix-provider-types/src/maybe_send.rs:14 |
| MaybeSync | phoenix-provider-types | crates/phoenix-provider-types/src/maybe_send.rs:19 |
| MaybeSync | phoenix-provider-types | crates/phoenix-provider-types/src/maybe_send.rs:24 |
| RequestLogger | phoenix-provider-types | crates/phoenix-provider-types/src/request_log.rs:31 |
| RequestLogHandle | phoenix-provider-types | crates/phoenix-provider-types/src/request_log.rs:35 |
| LoggerHandleExt | phoenix-provider-types | crates/phoenix-provider-types/src/request_log.rs:90 |
| ProviderRetry | phoenix-provider-types | crates/phoenix-provider-types/src/retry.rs:164 |
| AuthProvider | phoenix-providers | crates/phoenix-providers/src/api_client.rs:216 |
| DecisionProvider | phoenix-providers | crates/phoenix-providers/src/decision.rs:82 |
| KeyResolver | phoenix-providers | crates/phoenix-providers/src/declarative.rs:247 |
| ProviderConnection | phoenix-providers | crates/phoenix-providers/src/live_voice_provider.rs:39 |
| LiveVoiceProvider | phoenix-providers | crates/phoenix-providers/src/live_voice_provider.rs:85 |
| LiveTransport | phoenix-providers | crates/phoenix-providers/src/live.rs:21 |
| LiveProtocol | phoenix-providers | crates/phoenix-providers/src/live.rs:27 |
| AgentContext | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/agent_traits.rs:51 |
| MessageHistory | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/agent_traits.rs:305 |
| ChatCompletion | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/chat_completion/traits.rs:19 |
| Tool | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/chat_completion/traits.rs:97 |
| ToolBox | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/chat_completion/traits.rs:125 |
| Transformer | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:29 |
| BatchableTransformer | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:130 |
| Loader | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:239 |
| ChunkerTransformer | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:317 |
| NodeCache | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:419 |
| EmbeddingModel | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:525 |
| SparseEmbeddingModel | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:584 |
| SimplePrompt | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:654 |
| Persist | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:713 |
| WithIndexingDefaults | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:820 |
| WithBatchIndexingDefaults | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:826 |
| StructuredPrompt | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:854 |
| DynStructuredPrompt | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/indexing_traits.rs:871 |
| Chunk | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/node.rs:38 |
| TransformQuery | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:20 |
| SearchStrategy | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:95 |
| Retrieve | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:99 |
| TransformResponse | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:161 |
| Answer | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:223 |
| EvaluateQuery | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query_traits.rs:285 |
| QueryState | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query.rs:184 |
| CanRetrieve | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/query.rs:186 |
| SearchFilter | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/search_strategies/mod.rs:17 |
| EstimateTokens | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/token_estimation.rs:28 |
| Estimatable | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/token_estimation.rs:81 |
| ToolExecutor | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/tool_executor.rs:29 |
| ExecutorExt | swiftide-core | crates/phoenix-rag/vendor/swiftide-core/src/tool_executor.rs:169 |
| Searcher | phoenix-research | crates/phoenix-research/src/lib.rs:303 |
| Reader | phoenix-research | crates/phoenix-research/src/lib.rs:315 |
| Completer | phoenix-research | crates/phoenix-research/src/lib.rs:338 |
| AcpStreamServer | phoenix-roaming | crates/phoenix-roaming/src/node.rs:39 |
| SkillTaskExecutor | phoenix-skill-evolution | crates/phoenix-skill-evolution/src/pipeline.rs:57 |
| JobRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/acceptance.rs:86 |
| AgentMessageRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/agent_message_repository.rs:10 |
| ApprovalRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/approval_repository.rs:9 |
| ArtifactRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/artifact_repository.rs:9 |
| AssessmentRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/assessment.rs:48 |
| AssistantRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/assistant_repository.rs:9 |
| AuditReadRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/audit_repository.rs:8 |
| AutomationRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/automations.rs:57 |
| AutopilotRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/autopilot.rs:42 |
| BatchRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/batches.rs:33 |
| BotConfigRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/bot_config_repository.rs:9 |
| BotRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/bot_repository.rs:13 |
| SwarmRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/bot_repository.rs:62 |
| CapabilityLedger | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/capability_ledger.rs:98 |
| CapabilityRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/capability_repository.rs:8 |
| CompanyOsRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/company_os.rs:869 |
| ContextWindowRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/context_windows.rs:77 |
| ConversationRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/conversation_repository.rs:13 |
| CronRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/cron_repository.rs:10 |
| CrossSessionRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/cross_session.rs:76 |
| DelegationRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/delegation_repository.rs:69 |
| EffectsRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/effects.rs:84 |
| EstopRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/estop_repository.rs:8 |
| EvolutionRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/evolution_repository.rs:12 |
| ExpertRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/expert_repository.rs:18 |
| FileIntentRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/file_intent_repository.rs:26 |
| GoalContractRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/goal_contract_repository.rs:9 |
| GoalRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/goal_repository.rs:9 |
| GroupGraphRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/group_graph_repository.rs:14 |
| StorageHealthRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/health_repository.rs:8 |
| IdentityRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/identity.rs:63 |
| LearningRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/learning_repository.rs:11 |
| ManagedSubagentRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/managed_subagent_repository.rs:9 |
| McpTaskRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/mcp_task_repository.rs:152 |
| MemoryRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/memory_repository.rs:14 |
| ModRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/mod_repository.rs:8 |
| NotificationRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/notification_repository.rs:9 |
| OperationsRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/operations_repository.rs:8 |
| OvernightRunRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/overnight.rs:93 |
| OwnershipRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/ownership.rs:61 |
| PeerRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/peer_repository.rs:9 |
| PlanEvolutionRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/plan_evolution.rs:86 |
| ProactiveCandidateRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/proactive_candidates.rs:203 |
| ProjectRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/project_repository.rs:10 |
| ProviderDiagnosticsRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/provider_diagnostics.rs:71 |
| RepairRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/repair_repository.rs:8 |
| RoutingRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/routing_repository.rs:9 |
| RunRecoveryRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/run_recovery.rs:59 |
| RunRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/run_repository.rs:9 |
| ScheduledJobRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/scheduled.rs:96 |
| ScopeRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/scope.rs:28 |
| ScorecardRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/scorecard_repository.rs:72 |
| SessionSearchRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/search_repository.rs:9 |
| SessionSnapshotRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/session_snapshot.rs:32 |
| ImportAdapter | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/session_snapshot.rs:73 |
| SkillRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/skill_repository.rs:11 |
| TaskRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/task_repository.rs:19 |
| ToolLedgerRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/tool_ledger.rs:113 |
| UsageRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/usage_repository.rs:18 |
| WarRoomRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/war_rooms.rs:6 |
| WorkflowRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/workflow_repository.rs:11 |
| WorktreeRepository | phoenix-storage-surrealdb | crates/phoenix-storage-surrealdb/src/contracts/worktree.rs:74 |
| EventSink | phoenix-subagents | crates/phoenix-subagents/src/events.rs:112 |
| SubagentExecutor | phoenix-subagents | crates/phoenix-subagents/src/executor.rs:29 |
| SubagentExtension | phoenix-subagents | crates/phoenix-subagents/src/lib.rs:215 |
| SubagentPlanner | phoenix-subagents | crates/phoenix-subagents/src/planner.rs:70 |
| SubagentPresetProvider | phoenix-subagents | crates/phoenix-subagents/src/preset.rs:86 |
| SubagentRecovery | phoenix-subagents | crates/phoenix-subagents/src/recovery.rs:56 |
| Named | phoenix-subagents | crates/phoenix-subagents/src/registry.rs:23 |
| SpecialistRoleProvider | phoenix-subagents | crates/phoenix-subagents/src/role.rs:60 |
| SubagentResultCollector | phoenix-subagents | crates/phoenix-subagents/src/runtime.rs:128 |
| SubagentRunStore | phoenix-subagents | crates/phoenix-subagents/src/store.rs:156 |
| SpawnGate | phoenix-subagents | crates/phoenix-subagents/src/strategy.rs:36 |
| DelegationStrategy | phoenix-subagents | crates/phoenix-subagents/src/strategy.rs:69 |
| SubagentVerifier | phoenix-subagents | crates/phoenix-subagents/src/verifier.rs:66 |
| WorkflowPattern | phoenix-subagents | crates/phoenix-subagents/src/workflow.rs:170 |
| SwarmStore | phoenix-swarm | crates/phoenix-swarm/src/storage/mod.rs:36 |
| CommsChannel | phoenix-swarms | crates/phoenix-swarms/src/channels.rs:27 |
| SwarmLlm | phoenix-swarms | crates/phoenix-swarms/src/llm.rs:118 |
| SwarmsMemory | phoenix-swarms | crates/phoenix-swarms/src/memory.rs:25 |
| SwarmsStore | phoenix-swarms | crates/phoenix-swarms/src/store/mod.rs:135 |
| SwarmStructure | phoenix-swarms | crates/phoenix-swarms/src/structures/mod.rs:190 |
| SwarmTool | phoenix-swarms | crates/phoenix-swarms/src/tools.rs:33 |
| ToolHandler | phoenix-tools | crates/phoenix-tools/src/handlers.rs:56 |
| SandboxBackend | phoenix-tools | crates/phoenix-tools/src/sandbox.rs:32 |
| Presents | phoenix-trust | crates/phoenix-trust/src/evidence.rs:117 |
| PathExt | phoenix-utils-absolute-path | crates/phoenix-utils-absolute-path/src/lib.rs:274 |
| PathBufExt | phoenix-utils-absolute-path | crates/phoenix-utils-absolute-path/src/lib.rs:288 |
| Transcriber | phoenix-voice | crates/phoenix-voice/src/lib.rs:226 |
| Synthesizer | phoenix-voice | crates/phoenix-voice/src/lib.rs:235 |
| SearchProvider | phoenix-web | crates/phoenix-web/src/search/mod.rs:349 |
| WorkflowDriver | phoenix-workflow-js | crates/phoenix-workflow-js/src/driver.rs:275 |
| ToolInvoker | phoenix-workflow-js | crates/phoenix-workflow-js/src/driver.rs:341 |
| ModelProvider | phoenix-workflow | crates/phoenix-workflow/src/model_policy.rs:186 |

## Frontend test discovery

| Suite | In current default glob |
|---|---|
| src/lib/absent-value-honesty.test.mjs | yes |
| src/lib/activity.test.mjs | yes |
| src/lib/agent-mentions.test.mjs | yes |
| src/lib/agent-status.test.mjs | yes |
| src/lib/agent-ui.test.mjs | yes |
| src/lib/apex.test.mjs | yes |
| src/lib/arena.test.mjs | yes |
| src/lib/auth-session.test.mjs | yes |
| src/lib/autonomous-command-display.test.mjs | yes |
| src/lib/benchmarks.test.mjs | yes |
| src/lib/bot-capabilities.test.mjs | yes |
| src/lib/bot-detail-panel.test.mjs | yes |
| src/lib/bot-detail-view.test.mjs | yes |
| src/lib/bot-detail.test.mjs | yes |
| src/lib/bot-forge-client.test.mjs | yes |
| src/lib/bot-model-config-view.test.mjs | yes |
| src/lib/bot-model-config.test.mjs | yes |
| src/lib/bot-roster-filters.test.mjs | yes |
| src/lib/bot-roster-labels.test.mjs | yes |
| src/lib/bot-routines.test.mjs | yes |
| src/lib/bot-smoke-client.test.mjs | yes |
| src/lib/bot-subagent-preset.test.mjs | yes |
| src/lib/bot-task-stats-honesty.test.mjs | yes |
| src/lib/bot-thread-routing.test.mjs | yes |
| src/lib/bot-working-status.test.mjs | yes |
| src/lib/bots-activity-client.test.mjs | yes |
| src/lib/bots-files-client.test.mjs | yes |
| src/lib/channels-disabled-honesty.test.mjs | yes |
| src/lib/channels.test.mjs | yes |
| src/lib/chat-empty-state-leanness.test.mjs | yes |
| src/lib/chat-only-layout.test.mjs | yes |
| src/lib/chat-panel-layout.test.mjs | yes |
| src/lib/chat-request-error.test.mjs | yes |
| src/lib/chat-run-replay.test.mjs | yes |
| src/lib/chat-shell-breadcrumb.test.mjs | yes |
| src/lib/chat-shell-dedupe.test.mjs | yes |
| src/lib/chat-shell-landing-overflow.test.mjs | yes |
| src/lib/chat-stream.test.mjs | yes |
| src/lib/chat-support-id.test.mjs | yes |
| src/lib/collaboration-surfaces-honesty.test.mjs | yes |
| src/lib/comm-group-roster.test.mjs | yes |
| src/lib/company.test.mjs | yes |
| src/lib/completion-view.test.mjs | yes |
| src/lib/completion.test.mjs | yes |
| src/lib/console-stats-agent-honesty.test.mjs | yes |
| src/lib/context-window.test.mjs | yes |
| src/lib/control-semantics.test.mjs | yes |
| src/lib/conversation-goal.test.mjs | yes |
| src/lib/default-agent.test.mjs | yes |
| src/lib/delegated-work-panel.test.mjs | yes |
| src/lib/delegation-graph.test.mjs | yes |
| src/lib/delegation-mode-view.test.mjs | yes |
| src/lib/delegation-opt-in.test.mjs | yes |
| src/lib/delegation-preference.test.mjs | yes |
| src/lib/design-tokens.test.mjs | yes |
| src/lib/dm-kind-honesty.test.mjs | yes |
| src/lib/dynamic-plan-view.test.mjs | yes |
| src/lib/dynamic-plan-wiring.test.mjs | yes |
| src/lib/edit-regenerate.test.mjs | yes |
| src/lib/effects-view.test.mjs | yes |
| src/lib/evolution-update.test.mjs | yes |
| src/lib/evolution.test.mjs | yes |
| src/lib/execution-modes-view.test.mjs | yes |
| src/lib/execution-modes-wiring.test.mjs | yes |
| src/lib/external-alpha-view.test.mjs | yes |
| src/lib/features-not-reported.test.mjs | yes |
| src/lib/file-write-honesty.test.mjs | yes |
| src/lib/fleet-health-honesty.test.mjs | yes |
| src/lib/free-catalog-view.test.mjs | yes |
| src/lib/freeModels.test.mjs | yes |
| src/lib/goal-view.test.mjs | yes |
| src/lib/goals.test.mjs | yes |
| src/lib/group-activity-view.test.mjs | yes |
| src/lib/group-activity.test.mjs | yes |
| src/lib/group-avatar-view.test.mjs | yes |
| src/lib/group-avatar.test.mjs | yes |
| src/lib/group-coordination.test.mjs | yes |
| src/lib/groups-nesting-honesty.test.mjs | yes |
| src/lib/groups-profile.test.mjs | yes |
| src/lib/groups-tree.test.mjs | yes |
| src/lib/harness-lab-view.test.mjs | yes |
| src/lib/harness-lab.test.mjs | yes |
| src/lib/history-store.test.mjs | yes |
| src/lib/hit-targets.test.mjs | yes |
| src/lib/idempotency.test.mjs | yes |
| src/lib/initial-thread-selection.test.mjs | yes |
| src/lib/insert-menu.test.mjs | yes |
| src/lib/integration.test.mjs | yes |
| src/lib/intelligence.test.mjs | yes |
| src/lib/invite.test.mjs | yes |
| src/lib/kanban-board.test.mjs | yes |
| src/lib/kanban-card-keyboard.test.mjs | yes |
| src/lib/kanban-company.test.mjs | yes |
| src/lib/kanban-filter-options.test.mjs | yes |
| src/lib/kill-switch-usage-honesty.test.mjs | yes |
| src/lib/lion-pet-close.test.mjs | yes |
| src/lib/lion-pet.test.mjs | yes |
| src/lib/load-failure-honesty.test.mjs | yes |
| src/lib/memory-status.test.mjs | yes |
| src/lib/memory.test.mjs | yes |
| src/lib/mentions-preview-client.test.mjs | yes |
| src/lib/messages-view.test.mjs | yes |
| src/lib/model-capabilities.test.mjs | yes |
| src/lib/model-menu.test.mjs | yes |
| src/lib/mods-view.test.mjs | yes |
| src/lib/mods.test.mjs | yes |
| src/lib/network-wait.test.mjs | yes |
| src/lib/network.test.mjs | yes |
| src/lib/notifications.test.mjs | yes |
| src/lib/operator.test.mjs | yes |
| src/lib/overview.test.mjs | yes |
| src/lib/peer-network-view.test.mjs | yes |
| src/lib/phoenix-transport.test.mjs | yes |
| src/lib/phoenix/phoenix.test.mjs | no — run explicitly |
| src/lib/policy.test.mjs | yes |
| src/lib/project-deep-links.test.mjs | yes |
| src/lib/project-detail.test.mjs | yes |
| src/lib/project-hub.test.mjs | yes |
| src/lib/project-inspector-view.test.mjs | yes |
| src/lib/project-inspector.test.mjs | yes |
| src/lib/project-labels.test.mjs | yes |
| src/lib/project-overview.test.mjs | yes |
| src/lib/projects-crew.test.mjs | yes |
| src/lib/projects.test.mjs | yes |
| src/lib/prose-contrast.test.mjs | yes |
| src/lib/qr-decode.test.mjs | yes |
| src/lib/qr-encode.test.mjs | yes |
| src/lib/qr-scan-loop.test.mjs | yes |
| src/lib/reliability-view.test.mjs | yes |
| src/lib/reliability.test.mjs | yes |
| src/lib/rendered-honesty-markup.test.mjs | yes |
| src/lib/run-inspector-defects.test.mjs | yes |
| src/lib/run-verification-view.test.mjs | yes |
| src/lib/run-verification-wiring.test.mjs | yes |
| src/lib/runs-inspector-picker.test.mjs | yes |
| src/lib/runs-inspector-timeline.test.mjs | yes |
| src/lib/runs-inspector.test.mjs | yes |
| src/lib/runs.test.mjs | yes |
| src/lib/runtime-visibility.test.mjs | yes |
| src/lib/rust-route-contract.test.mjs | yes |
| src/lib/scheduled-double-create-honesty.test.mjs | yes |
| src/lib/sentinel-view.test.mjs | yes |
| src/lib/server-reasons.test.mjs | yes |
| src/lib/side-effects.test.mjs | yes |
| src/lib/sidebar-scroll.test.mjs | yes |
| src/lib/slash-palette-runnable.test.mjs | yes |
| src/lib/speech.test.mjs | yes |
| src/lib/sse-reducer.test.mjs | yes |
| src/lib/subagent-capacity.test.mjs | yes |
| src/lib/subagent-catalog-view.test.mjs | yes |
| src/lib/subagent-defaults.test.mjs | yes |
| src/lib/subagent-events.test.mjs | yes |
| src/lib/subagent-scenarios.test.mjs | yes |
| src/lib/supervision-stub-parity.test.mjs | yes |
| src/lib/swarm-preference.test.mjs | yes |
| src/lib/swarm-run-board.test.mjs | yes |
| src/lib/swarm-send.test.mjs | yes |
| src/lib/swarm-structure-view.test.mjs | yes |
| src/lib/swarm-structure-wiring.test.mjs | yes |
| src/lib/system-probe-honesty.test.mjs | yes |
| src/lib/tailwind-class-guard.test.mjs | yes |
| src/lib/tasks.test.mjs | yes |
| src/lib/teamops.test.mjs | yes |
| src/lib/test_fe_audit_command_registry.test.mjs | yes |
| src/lib/test_fe_audit_teamops_read_honesty.test.mjs | yes |
| src/lib/text-encoding.test.mjs | yes |
| src/lib/thread-sidebar-new-chat.test.mjs | yes |
| src/lib/threads-ext.test.mjs | yes |
| src/lib/time.test.mjs | yes |
| src/lib/todo-plan-events.test.mjs | yes |
| src/lib/tool-card-button-nesting.test.mjs | yes |
| src/lib/tool-status-honesty.test.mjs | yes |
| src/lib/transcript-tools.test.mjs | yes |
| src/lib/ui-legibility.test.mjs | yes |
| src/lib/utility-approvals.test.mjs | yes |
| src/lib/war-room-view.test.mjs | yes |
| src/lib/war-room.test.mjs | yes |
| src/lib/workflows-observability.test.mjs | yes |
| src/lib/workflows.test.mjs | yes |
| src/lib/workforce-project-picker.test.mjs | yes |
| src/lib/workshop.test.mjs | yes |
| src/lib/workspace-menu-geometry.test.mjs | yes |
| src/lib/workspace-nav.test.mjs | yes |
| src/lib/workspace-sheet.test.mjs | yes |
| tests/branding.test.mjs | no — run explicitly |
| tests/reasoning-effort.test.mjs | no — run explicitly |

## Storage audit — static candidates only

```json
{
  "facade_operations": 1534,
  "distinct_facade_operation_names": 975,
  "unavailable_operations": 192,
  "unavailable_with_candidate_callers": 77,
  "memory_contracts_without_native_method": [
    "cognitive_overview"
  ],
  "main_schema_unique_tables": 234,
  "repeated_table_declarations": {},
  "alternate_engine_dependency_references": 8
}
```

## Inspection limitations / skipped paths

No path was skipped by the bounded source scan.

## Unverified release gates

- [ ] runtime bindings and required-plugin readiness
- [ ] reference-based persistence parity
- [ ] all intended/excluded package builds
- [ ] host-enforced API namespaces and ownership
- [ ] browser-to-database E2E
- [ ] populated schema upgrades and interruption recovery
- [ ] live backup/restore and production deployment
