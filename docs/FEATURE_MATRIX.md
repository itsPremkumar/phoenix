# Feature matrix

Maturity is based on source and test evidence from the repository audit, not on
marketing claims. Test counts are declarations, not executed results.

Legend: **I** implemented · **P** partial · **E** experimental · **Pl** planned

| Capability | Status | Crate(s) | Evidence / caveat |
|---|---|---|---|
| Agent turn loop | I | `phoenix-agent` | `run_loop`; 338 test attributes |
| Streaming + cancellation | I | `phoenix-agent` | Cancel token per run; dedicated tests |
| Approval parking/resume | I | `phoenix-agent`, `phoenix-api` | Durable `AwaitingApproval` state |
| Interrupted-run recovery | I | `phoenix-agent` | Recovery tests |
| Native delegation | I | `phoenix-agent`, `phoenix-subagents` | delegate/transfer/spawn |
| Subagent runtime | I | `phoenix-subagents` | 140 tests; 12-state machine |
| Task scheduler worker | I | `phoenix-orchestrator` | Lease heartbeats; 178 tests |
| Goal autopilot | P | `phoenix-goal-engine` | 22 tests, mostly pure logic |
| Swarm structures | P | `phoenix-swarm` | ~1 test per structure |
| Swarm leases/messaging | P | `phoenix-swarm` | 0 unit tests in those modules |
| Superagent orchestration | I | `phoenix-superagent` | 433 tests |
| Superagent delegation ladder | P | `phoenix-superagent` + host | Empty handles by default |
| Proactive engine | I | `phoenix-proactive` | 140 tests; wired tick loop |
| Proactive changefeed consumer | E | `phoenix-proactive` | Unused outside crate |
| Fleet | E | `phoenix-fleet` | 110 lines, 0 tests |
| Workforce councils / war room | E | `phoenix-workforce` | In-memory types only |
| Model router + fallback | I | `phoenix-models` | 209 tests; fallback opt-in |
| Provider implementations | I | `phoenix-ai-providers`, `phoenix-model-providers` | 257 + 298 tests |
| OAuth flows | I | `phoenix-ai-oauth` | 80 tests |
| Memory substrate + retrieval | I | memory family, storage | Hybrid BM25+HNSW+graph |
| Semantic embeddings by default | P | `phoenix-memory-types` | Default is token hashing |
| Graph RAG | I | `phoenix-graph-engine` | HippoRAG/PPR; vendored Swiftide |
| Context compaction | I | `phoenix-agent` | Micro + full + archive |
| Context-management crate | E | `phoenix-context-management` | Unwired |
| Tool registry + policy | I | `phoenix-tools` | Approvals, hooks, ledger |
| Browser tools | I | `phoenix-browser` | CDP |
| Code mode | I | `phoenix-code-mode` | Boa JS sandbox |
| Managed processes | I | `phoenix-unified-exec` | PTY, buffers |
| Python tools | Pl | `phoenix-python` | Empty crate |
| MCP client + tasks | I | `phoenix-mcp`, `phoenix-mcp-tasks` | stdio JSON-RPC |
| A2A | P | `phoenix-a2a` | Compatibility subset |
| ACP | I | `phoenix-acp` | `phoenix acp` |
| Channels | I | `phoenix-channels` | Messaging adapters |
| Phoenix Link | E | `phoenix-link` | Config-gated, 0 tests |
| CLI | I | `phoenix-cli` | 55 top-level commands |
| HTTP API | I | `phoenix-api` + 18 crates | 1,346 unique host paths; some 501s |
| Web UI | I (shell) / P (verification) | `frontend` | 43 views; 5 e2e-tested |
| TUI (shipped) | P | `phoenix-tui` + CLI | Single transcript pane |
| Full agent TUI | E | `phoenix-agent-terminal-ui` | 107k lines, unwired |
| Supervisor / service | I | `phoenix-supervisor` | systemd/launchd/Task Scheduler |
| App-server JSON-RPC | P | `phoenix-cli` | Partial method set |
| External SurrealDB storage | I | storage family | 291 tables, 117 migration versions |
| Backup / restore | I | `phoenix-storage-backup` | Manifest verify + staged switch |
| Migration ledger | I | `phoenix-surreal-engine`, `phoenix-storage-schema` | Checksums, append-only |
| Compat store completeness | P | `phoenix-storage-facade` | 140 `unavailable()` operations |
| Owner-scoped isolation | I | storage family | App-level scoping (root signin) |
| OS sandbox | I | `phoenix-sandbox` | Platform-specific; configurable |
| Plugin host lifecycle | I | `phoenix-plugins` | Rollback, health, shutdown |
| Plugin reachability | P | ecosystem | 86 definitions, 36 reachable, 12 unresolved |
| Desktop shell (Tauri) | E | `frontend/src-tauri` | Real shell; runtime origin unverified |
| Desktop launcher (WinForms) | P | `apps/desktop` | No project file; committed binaries |
| Downloader | E | `apps/downloader` | Explicit stub |
| Production readiness | Pl | whole project | `production_ready: false`, 7 gates |
