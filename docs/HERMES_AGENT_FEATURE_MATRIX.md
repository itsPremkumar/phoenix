# Hermes Agent → Phoenix Feature Matrix

**Reference:** <https://github.com/NousResearch/hermes-agent> @ `0b10b9f8`
**Program:** [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](HERMES_AGENT_PARITY_PROGRAM.md)

> **v0.22.5 update:** the matrix below is complete against the pinned `0b10b9f8`
> snapshot. Upstream moved on (1,124 commits to `cb757fac59`,
> v0.22.5+canary); the follow-up porting ledger for that window — delegation v3
> (pluggable backends, routes, speed tiers, session pinning), MCP cost metering
> and live `tool.progress`, the browser URL policy, usage gauges and the token
> memo — lives in [`HERMES_V022_DELTA.md`](HERMES_V022_DELTA.md), with the same
> evidence rules.

Status vocabulary — identical to the Codex program:

| Status | Meaning |
|---|---|
| `IMPLEMENTED` | Ported, and a test or recorded run proves the behaviour |
| `PARTIAL` | Some of the behaviour exists; the gap is named |
| `NOT_STARTED` | No work has begun |
| `EXCLUDED` | Deliberately not ported; the reason is recorded |
| `BLOCKED` | Waiting on another phase |

A row may only be promoted to `IMPLEMENTED` with source evidence — a test
name, a file path, or a recorded run. No exceptions.

---

## 1. Learning loop

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 1.1 | Background review fork | `agent/background_review.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` `run_review_fork` | IMPLEMENTED | fork may use read-only tools; `crates/plugins/agents/phoenix-agent` tests |
| 1.2 | `/learn` skill authoring | `agent/learn_prompt.py` | `crates/plugins/learning/phoenix-learning/src/learn.rs` | IMPLEMENTED | 6 tests in `phoenix_learning::learn` |
| 1.3 | Curator lifecycle (stale→archive) | `agent/curator.py` | `crates/plugins/learning/phoenix-learning/src/curator.rs` | IMPLEMENTED | 7 tests; never deletes; pinned exempt |
| 1.4 | Curator backups + rollback | `agent/curator_backup.py` | `crates/plugins/learning/phoenix-learning/src/curator.rs` | IMPLEMENTED | `backup`, `restore_from_backup`, `backups` |
| 1.5 | Skill ledger (before/after hash) | `tools/skill_ledger.py` | `crates/plugins/learning/phoenix-learning/src/ledger.rs` | IMPLEMENTED | 7 tests; append-only JSONL |
| 1.6 | Memory nudge (every N turns) | `agent/turn_context.py:758` | `crates/plugins/learning/phoenix-learning/src/nudge.rs` | IMPLEMENTED | rides the user message, never the system prompt |
| 1.7 | Skill nudge (every N turns) | `agent/agent_init.py:1388` | `crates/plugins/learning/phoenix-learning/src/nudge.rs` | IMPLEMENTED | 7 tests in `phoenix_learning::nudge` |
| 1.8 | `MEMORY.md` / `USER.md` dual store | `tools/memory_tool_store.py` | `crates/plugins/learning/phoenix-learning/src/store.rs` | IMPLEMENTED | 11 tests; capped on write; frozen snapshot |
| 1.9 | FTS5 session index | `hermes_state_fts.py` | `migrations/0026_session_search.sql` | IMPLEMENTED | external-content FTS5; triggers; rebuild drops them first |
| 1.10 | `session_search` tool | `tools/session_search_tool.py` | `crates/plugins/tools/phoenix-tools/src/lib.rs` | IMPLEMENTED | discovery/scroll/read/browse; no LLM calls |
| 1.11 | Learning graph / journey | `agent/learning_graph.py` | `crates/plugins/learning/phoenix-learning/src/graph.rs` | IMPLEMENTED | 9 tests; `/api/learning/graph`; `phoenix learn graph` |
| 1.12 | Skill usage telemetry | `tools/skill_usage.py` | `crates/phoenix-storage/src/skills.rs` | IMPLEMENTED | `skill_usage` counters and `last_used_at`; `SkillLibrary::record_use`; `/api/skills/usage` |

## 2. Tools and toolsets

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 2.1 | Toolset system | `toolsets.py` | `crates/plugins/tools/phoenix-tools/src/toolsets.rs` | IMPLEMENTED | 8 tests; `/api/toolsets`; `[tools] enabled_toolsets` |
| 2.2 | Progressive tool disclosure | `tools/tool_search.py` | `crates/plugins/tools/phoenix-tools/src/tool_search.rs` | IMPLEMENTED | 9 tests; `tool_search`/`tool_describe`/`tool_call` |
| 2.3 | Tool handler trait table | `model_tools.py:handle_function_call` | `crates/plugins/tools/phoenix-tools/src/handlers.rs` | IMPLEMENTED | one `ToolHandler` trait and a name→handler table; the registry dispatches by lookup instead of a long `match`; plugin, MCP and external-plugin tools still resolve by prefix |
| 2.4 | Tool output spill | `tools/tool_output_limits.py` | `crates/plugins/tools/phoenix-tools/src/spill.rs` | IMPLEMENTED | head+tail window; the overflow is recoverable with `fs_read` |
| 2.5 | `todo_list` | `tools/` | `crates/plugins/tools/phoenix-tools/src/lib.rs` `update_plan` | IMPLEMENTED | Phoenix's `update_plan` is the same capability under a different name |
| 2.6 | `clarify` | `tools/` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | the run parks; the operator's note is the answer |
| 2.7 | `execute_code` kernel | `tools/code_execution_tool.py` | `crates/plugins/tools/phoenix-tools/src/code_exec.rs` | IMPLEMENTED | a fresh process per call; workspace temp file; timeout kill; bounded output; 11 tests (Node and Python) |
| 2.8 | Browser toolset | `tools/browser_tool.py` | `crates/plugins/tools/phoenix-tools/src/browser.rs` | IMPLEMENTED | 15 CDP tools (navigate, click, type, extract, screenshot, history, close, snapshot, scroll, back, press, get_images, console, dialog, cdp) over a hand-rolled WebSocket; only `http`/`https`/`data:text/html` URLs; the raw DevTools escape hatch is read-only; opt-in `[tools] browser = true`; the fake-server WebSocket test and the real-Chrome navigate/click/screenshot test |
| 2.9 | `vision_analyze` | `tools/vision_tools.py` | `crates/plugins/tools/phoenix-tools/src/vision.rs` | IMPLEMENTED | the image is sent inline; a scripted provider sees the image part and its answer returns; 4 tests |
| 2.10 | TTS / STT | `tools/tts_tool.py` | `crates/plugins/tools/phoenix-tools/src/audio.rs` | IMPLEMENTED | `text_to_speech` saves WAV in the workspace; `transcribe_audio` posts multipart; local HTTP tests |
| 2.11 | `web_extract` | `tools/web_tools.py` | `crates/plugins/tools/phoenix-tools/src/web_extract.rs` | IMPLEMENTED | the HTML is reduced to text; a private address is refused |
| 2.12 | `image_generate` editing | `tools/image_generation_tool.py` | `crates/plugins/tools/phoenix-tools/src/images.rs` | IMPLEMENTED | generation and `/images/edits` multipart; `image_path` on the tool; 4 tests including `an_edit_request_builds_a_multipart_body` |
| 2.13 | `cronjob_manage` | `tools/cronjob_tools.py` | `crates/plugins/tools/phoenix-tools/src/lib.rs` | IMPLEMENTED | list/add/pause/resume/remove/runs; `phoenix jobs`; `/api/jobs` |
| 2.14 | `delegate_task` | `tools/delegate_tool.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | one tool selects a specialist with `agent`; `the_unified_delegate_task_selects_a_specialist_by_name` |
| 2.15 | 55+ core tools | `model_tools.py` | `crates/plugins/tools/phoenix-tools/src/utility.rs` | IMPLEMENTED | 78 built-in tools (33 core + 2 audio + 1 vision + 15 browser + 13 utility + 13 kanban + 1 process) across 66 spec definitions; upstream's core list is 56 names, and every one of them is implemented or excluded with a reason (§9) |
| 2.16 | `process_manage` | `tools/process_registry.py` | `crates/plugins/tools/phoenix-tools/src/process.rs` | IMPLEMENTED | list, poll, terminate and terminate-all over the managed process sessions the shell tools started; it cannot start a process itself |

## 3. Context, compaction, tokens

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 3.1 | Two-layer compaction | `agent/context_compressor.py` | `crates/plugins/agents/phoenix-agent/src/compaction.rs` | IMPLEMENTED | prune without a model call, then summarize; head and tail protected |
| 3.2 | Prune-before-summarize | `agent/context_compressor_prune.py` | `crates/plugins/agents/phoenix-agent/src/compaction.rs` | IMPLEMENTED | the tool results are pruned without a model call |
| 3.3 | Deterministic fallback summary | `agent/context_compressor_summary.py` | same | IMPLEMENTED | `deterministic_summary` quotes each speaker, cuts long lines and is bounded; 3 tests |
| 3.4 | Micro-compaction | `agent/micro_compaction.py` | `crates/plugins/agents/phoenix-agent/src/micro.rs` | IMPLEMENTED | old tool results are pruned in place before full compaction; 7 tests; a `micro_compaction` event |
| 3.5 | Model metadata / context window | `agent/model_metadata.py` | `crates/plugins/models/phoenix-models/src/metadata.rs` | IMPLEMENTED | a curated table; a model that is not in it keeps an *unknown* window |
| 3.6 | Usage + cost estimation | `agent/usage_pricing.py` | `crates/kernel/phoenix-core/src/model.rs` | IMPLEMENTED | a per-model pricing table separates cached input; the router attaches the estimate to both streaming and non-streaming usage; tests |
| 3.7 | `/insights` | `agent/insights.py` | `crates/hosts/phoenix-cli/src/insights.rs` | IMPLEMENTED | `phoenix insights` and the TUI `/insights [run]`; requests, failures, tokens, cache hits, cost and latency over the usage journal; 7 tests |
| 3.8 | Context files + injection scan | `agent/prompt_builder.py` | `crates/plugins/agents/phoenix-agent/src/context_files.rs` | IMPLEMENTED | 11 tests; CWD only; hostile files refused |
| 3.9 | Personalities | `hermes_cli/personality.py` | `crates/plugins/agents/phoenix-agent/src/personality.rs` | IMPLEMENTED | 7 tests; 14 built-ins; unknown name reported |
| 3.10 | Prompt-cache byte-stability | `agent/AGENTS.md` invariant | `crates/plugins/agents/phoenix-agent/src/lib.rs` `stable_system_prompt` | IMPLEMENTED | the stable prefix is built once per turn; a test asserts it does not change between steps |

## 4. Providers

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 4.1 | `ProviderProfile` registry | `providers/base.py` | `crates/kernel/phoenix-config/src/profile.rs` | IMPLEMENTED | the catalogue is TOML; `[[providers]] profile = "..."` |
| 4.2 | 26 bundled provider profiles | `plugins/model-providers/` | `crates/kernel/phoenix-config/profiles/providers.toml` | IMPLEMENTED | 26 shipped; every profile has a base URL; `the_builtin_catalogue_covers_twenty_six_provider_profiles` |
| 4.3 | Credential pool | `agent/credential_pool.py` | `crates/plugins/models/phoenix-models/src/credentials.rs` | IMPLEMENTED | a failed key is stepped over, not the provider |
| 4.4 | Auxiliary LLM routing | `agent/auxiliary_client.py` | `crates/plugins/models/phoenix-models/src/auxiliary.rs` | IMPLEMENTED | a side task walks the chain; the main model is the last resort |
| 4.5 | Model switching mid-session | `hermes_cli/model_switch.py` | `crates/hosts/phoenix-cli/src/tui.rs` | IMPLEMENTED | `/model <name>` specialises the runner before the next turn; an unknown name is refused; test |
| 4.6 | Fallback chain + cooldown | `agent/fallback_cooldown.py` | `crates/plugins/models/phoenix-models/src/router.rs` | IMPLEMENTED | `[[models]] fallbacks` are tried single-hop; the provider circuit breaker has a cooldown and a probe; tests |
| 4.7 | Nous Portal wire detection | `agent/nous_wire.py` | — | EXCLUDED | vendor-specific |
| 4.8 | Tool Gateway | `tools/managed_tool_gateway.py` | — | EXCLUDED | vendor-specific |
| 4.9 | Mixture of Agents | `agent/moa_loop.py` | `crates/plugins/models/phoenix-models/src/mixture.rs` | IMPLEMENTED | upstream: N reference models and an aggregator |

## 5. Delegation, scheduling, execution

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 5.1 | Unified `delegate_task` | `tools/delegate_tool.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | one tool selects a specialist by `agent`; `the_unified_delegate_task_selects_a_specialist_by_name` |
| 5.2 | Batch delegation + groups | `tools/delegate_tool_tasks.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | `tasks[]`; the grouped tasks report together, a failure is reported |
| 5.3 | Background delegation queue | `tools/async_delegation.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | `delegation_slots` is the bounded queue; `mode = "spawn"` returns a run id before the child finishes; `collect_subagent` waits; test |
| 5.4 | Per-subagent provider/model | `config.yaml: delegation` | `crates/kernel/phoenix-config/src/lib.rs` | IMPLEMENTED | bot model, then `subagent_model`/`subagent_provider`; a mismatched pair is an error; test asserts the child's upstream model |
| 5.5 | `output_schema` on child results | `delegation_output_schema.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | a check, not a gate: the raw answer always returns |
| 5.6 | Worktree isolation per child | `tools/subagent_worktree.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | opt-in `[orchestrator] delegation_worktree`; a sibling detached git worktree at HEAD; only the child's jail and workspace roots change; `a_delegated_worktree_is_checked_out_at_head_beside_the_workspace` |
| 5.7 | Heartbeats | `tools/delegate_tool_progress.py` | `crates/plugins/agents/phoenix-agent/src/lib.rs` | IMPLEMENTED | a periodic `agent.heartbeat` event has its own budget; `heartbeat_seconds`; a slow-child test |
| 5.8 | Cron job store | `cron/jobs.py` | `crates/phoenix-storage/src/scheduled.rs` | IMPLEMENTED | `scheduled_jobs` + `scheduled_runs`; 8 tests |
| 5.9 | Scheduler (at-most-once) | `cron/scheduler.py` | `crates/plugins/scheduling/phoenix-scheduler/` | IMPLEMENTED | the advance and the stamp are one write; the unique constraint is the backstop |
| 5.10 | Persistent goal loop | `hermes_cli/goals.py` | `crates/phoenix-storage/src/goals.rs` | IMPLEMENTED | the judge is fail-open; the budget is the backstop; the continuation is a user message |
| 5.11 | FS checkpoints | `tools/checkpoint_manager.py` | `crates/compat/storage/phoenix-checkpoint/` | IMPLEMENTED | upstream: a git-ref store in the workspace repository |
| 5.11b | Verification recipes | `agent/verify/` | `crates/plugins/delegation/phoenix-orchestrator/src/acceptance.rs` | IMPLEMENTED | `CommandRecipe` runs directly, never through a shell; workspace-relative cwd, timeout, exit-code measurement, stderr detail; `a_command_recipe_measures_the_real_exit_code` and `a_recipe_cannot_escape_the_workspace_or_skip_validation` |
| 5.12 | Kanban verbs on goals/tasks | `hermes_cli/kanban_db.py` | `crates/hosts/phoenix-cli/src/kanban.rs` | IMPLEMENTED | `phoenix kanban list/add/move/assign/show/goal` over tasks and goals; operator moves are limited to `pending`/`ready`/`blocked`; `kanban_lists_cards_and_assigns_an_owner` |
| 5.12b | Kanban tools for the agent | `tools/kanban_tools.py` | `crates/plugins/tools/phoenix-tools/src/kanban.rs` | IMPLEMENTED | 13 agent-callable tools (`kanban_list/show/create/comment/heartbeat/request_review/request_changes/block/unblock/link/attach/attach_url/attachments`); a card is a task row and the board never declares a card complete |
| 5.13 | `Environment` trait | `tools/environments/base.py` | `crates/plugins/tools/phoenix-environments/src/lib.rs` | IMPLEMENTED | one trait; the local machine and a container |
| 5.14 | Docker backend | `tools/environments/docker.py` | same | IMPLEMENTED | the container is reused; the network is off by default |
| 5.15 | SSH backend | `tools/environments/ssh.py` | same | IMPLEMENTED | BatchMode fails instead of prompting; every word is single-quoted; the directory is part of the remote command; tests | 
| 5.16 | Singularity backend | `tools/environments/singularity.py` | same | IMPLEMENTED | `exec --containall --no-home --pwd`; `singularity` or `apptainer`; tests |
| 5.17 | Modal / Daytona / Vercel | `tools/environments/{modal,daytona,vercel_sandbox}.py` | same | EXCLUDED | the vendor SDKs and live credentials cannot be verified in this repository; the `Environment` trait (5.13) is the extension point, and Docker/SSH/Singularity are the verified backends |

## 6. Ecosystem and surfaces

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 6.1 | External plugin loader | `hermes_cli/plugins_loader.py` | `crates/kernel/phoenix-plugins/src/manifest.rs` | IMPLEMENTED | the manifest, the discovery and the SHA pin |
| 6.2 | Plugin catalog + SHA pin | `plugin-catalog/` | `crates/kernel/phoenix-plugins/src/catalog.rs` | IMPLEMENTED | a tree that does not match its pin is reported |
| 6.3 | Process-isolated plugin host | `plugins/plugin_host.py` | `crates/kernel/phoenix-plugins/src/host.rs` | IMPLEMENTED | JSON-RPC over stdio; the plugin's tools are proxied |
| 6.4 | Capability registries | `agent/*_registry.py` | `crates/kernel/phoenix-plugins/src/registry.rs` | IMPLEMENTED | one selection rule for every provider kind |
| 6.5 | React + TS web app | `web/` (21 pages) | `apps/web/src/` | IMPLEMENTED | Vite + React 18 + TypeScript; 8 pages; typechecks clean |
| 6.6 | Chat over SSE | — | `apps/web/src/pages/Chat.tsx` | IMPLEMENTED | the turn is streamed, not polled every 700 ms |
| 6.7 | Login surface | `hermes_cli/dashboard_auth/` | `apps/web/src/pages/Login.tsx` | IMPLEMENTED | the token lives in `sessionStorage`; sign-out in the header |
| 6.8 | Approvals panel | - | `apps/web/src/pages/Approvals.tsx` | IMPLEMENTED | pending calls with a note/answer and a session scope; a decision is recorded before the resume; `npm run build` |
| 6.9 | TUI v2 (multiline, overlays) | `ui-tui/` | `crates/hosts/phoenix-cli/src/tui.rs` | IMPLEMENTED | Alt+Enter inserts a newline; the diff pane and the approval line are overlays; a configurable keymap |
| 6.10 | Diff viewer | `ui-tui/` | `crates/hosts/phoenix-cli/src/tui.rs` | IMPLEMENTED | every turn's diff is kept with a turn header; `+`/`-`/`@@` are coloured; `the_diff_viewer_keeps_every_turn` |
| 6.11 | ACP adapter | `acp_adapter/` | `crates/plugins/protocols/phoenix-a2a/src/lib.rs` | IMPLEMENTED | the protocol surface plus `phoenix acp` over stdio; 13 tests |
| 6.12 | Gateway contract generation | `tui_gateway/contracts/` | `crates/hosts/phoenix-cli/src/app_server.rs` | IMPLEMENTED | `app-server --contracts` prints every method, its parameters, aliases and the `turnCompleted` notification; test |
| 6.13 | Platform adapter interface | `gateway/platforms/base.py` | `crates/plugins/protocols/phoenix-gateway/src/adapter.rs` | IMPLEMENTED | one interface; the platforms are plugins |
| 6.14 | DM pairing | `gateway/pairing.py` | `crates/plugins/protocols/phoenix-gateway/src/pairing.rs` | IMPLEMENTED | code-based approval with an expiry, a rate limit and a lockout |
| 6.15 | 28 platform adapters | `plugins/platforms/` | — | EXCLUDED | the interface is the product; platforms are plugins |
| 6.16 | i18n | `agent/i18n.py` | `crates/kernel/phoenix-core/src/i18n.rs` | IMPLEMENTED | en/es/fr/de/hi/zh/ja; fallback, interpolation and environment detection; 11 tests; operator-facing strings only |
| 6.17 | Package manager | `pm/` | — | EXCLUDED | Python/uv-specific |
| 6.18 | Update fleet | `hermes_cli/update_cmd*.py` | — | EXCLUDED | installer concern |

## 7. Research and evaluation

| # | Feature | Hermes source | Phoenix target | Status | Evidence |
|---|---|---|---|---|---|
| 7.1 | Batch trajectory runner | `batch_runner.py` | `crates/plugins/governance/phoenix-evals/src/batch.rs` | IMPLEMENTED | the tool statistics come from the live registry |
| 7.2 | Trajectory compressor | `trajectory_compressor.py` | `crates/plugins/governance/phoenix-evals/src/compress.rs` | IMPLEMENTED | the head and the tail survive; a call and its result stay together |
| 7.3 | Compaction recall harness | `evals/compaction/` | `crates/plugins/governance/phoenix-evals/src/compaction.rs` | IMPLEMENTED | the questions come from the region that is about to be lost |
| 7.4 | Session-search schema harness | `evals/session_search_schema/` | `crates/plugins/governance/phoenix-evals/src/search.rs` | IMPLEMENTED | the index and its triggers are checked against the live database |
| 7.5 | Token accounting harness | `evals/token_accounting/` | `crates/plugins/governance/phoenix-evals/src/tokens.rs` | IMPLEMENTED | an estimate is never recorded as an observation |
| 7.6 | Provider wire/fallback harness | `evals/provider_wire/` | `crates/plugins/governance/phoenix-evals/src/provider.rs` | IMPLEMENTED | a bad request and refused credentials are terminal |
| 7.7 | Postmortem forensics | `evals/postmortem/forensics/` | `crates/plugins/governance/phoenix-evals/src/forensics.rs` | IMPLEMENTED | every figure is labelled observed or modelled; the two are never mixed |
| 7.8 | Tool-search harness | `evals/tool_search/` | `crates/plugins/governance/phoenix-evals/src/toolsearch.rs` | IMPLEMENTED | a tool that is neither visible nor findable is lost |

---

## 8. Already-ported Hermes surface (do not redo)

| Feature | Hermes source | Phoenix | Status |
|---|---|---|---|
| Self-evolution engine | `hermes-agent-self-evolution` | `crates/plugins/learning/phoenix-evolution/` | IMPLEMENTED |
| Evolution CLI + HTTP | — | `phoenix evolution`, `/api/evolution` | IMPLEMENTED |
| Evolution datasets (golden/synthetic) | — | `examples/evolution/*.json` | IMPLEMENTED |
| Promotion gate + rollback | — | `crates/plugins/learning/phoenix-evolution/src/promotion.rs` | IMPLEMENTED |
| Skill library (create/update/pin/archive/restore) | `tools/skill_manager_tool.py` | `crates/plugins/tools/phoenix-skills` | IMPLEMENTED |
| Staged background learning | `agent/background_review.py` (partial) | `[learning] background_review_enabled` | PARTIAL — superseded by 1.1 |
| Skill curator (basic) | `agent/curator.py` (partial) | `[learning] curator_enabled` | PARTIAL — superseded by 1.3 |
| MCP client | `tools/mcp_tool.py` | `crates/plugins/tools/phoenix-mcp` | IMPLEMENTED |
| MCP server | `mcp_serve.py` | `crates/plugins/tools/phoenix-mcp/src/server.rs` | IMPLEMENTED |
| Sandbox containment (Windows/Linux/macOS) | `tools/environments/local.py` (different) | `crates/platform/security/phoenix-sandbox` | IMPLEMENTED |
| Approval flow + execpolicy | `tools/approval.py` | `crates/plugins/agents/phoenix-agent/src/approvals.rs`, `crates/compat/security/phoenix-execpolicy` | IMPLEMENTED |

---

## 9. Audit against the upstream core tool list

The upstream tool list is `toolsets.py::_HERMES_CORE_TOOLS` at `0b10b9f8`: 56 core tool
names. Every one of them is either implemented in Phoenix under its own name, or
deliberately excluded with a reason.

| Upstream core tool | Phoenix | Note |
|---|---|---|
| `web_search`, `web_extract` | `web_search`, `web_extract` | the extract path refuses a private address |
| `terminal`, `process_manage` | `shell_exec`, `exec_command`, `write_stdin`, `process_manage` | the shell tools carry the allowlist and the approval flow |
| `read_file`, `write_file`, `patch`, `search_files` | `fs_read`, `fs_write`, `apply_patch`, `fs_find`/`fs_grep` | one name per upstream verb, plus the utilities |
| `vision_analyze`, `image_generate` | `vision_analyze`, `image_generate` | the image tool also edits, through `/images/edits` |
| `skills_list`, `skill_view`, `skill_manage` | `skill`, the skill-manager tools | the skill library is a linked extension |
| `browser_*` (13) | 15 `browser_*` tools | the raw DevTools escape hatch is read-only |
| `text_to_speech` | `text_to_speech` | the OpenAI-compatible audio shape |
| `todo_list` | `update_plan` | the same capability under another name |
| `memory` | `memory_read`, `memory_write` | |
| `session_search` | `session_search` | FTS5 over the message journal |
| `clarify` | `clarify` | the run parks; the operator's note is the answer |
| `execute_code`, `delegate_task` | `execute_code`, `delegate_task` | |
| `cronjob_manage` | `cronjob_manage` | |
| `kanban_*` (16) | 13 `kanban_*` tools plus `phoenix kanban` | a card is a task row; the board never declares a card complete |
| `computer_use` | — | EXCLUDED: it drives the local desktop, which needs an interactive session and an input-injection driver. Phoenix's model is headless containment. |
| `manage_connections` | — | EXCLUDED: it manages third-party accounts, which needs credentials. |
| `browser_vault` | — | EXCLUDED: it stores site credentials; Phoenix stores provider credentials in the local credential store, not the page's. |
| `browser_exec` | — | EXCLUDED: it runs arbitrary script in the page. Phoenix's browser refuses that on purpose. |

---

## 10. Summary counts

| Section | Rows | IMPLEMENTED | PARTIAL | NOT_STARTED | EXCLUDED |
|---|---|---|---|---|---|
| 1. Learning loop | 12 | 12 | 0 | 0 | 0 |
| 2. Tools and toolsets | 16 | 16 | 0 | 0 | 0 |
| 3. Context, compaction, tokens | 10 | 10 | 0 | 0 | 0 |
| 4. Providers | 9 | 7 | 0 | 0 | 2 |
| 5. Delegation, scheduling, execution | 19 | 18 | 0 | 0 | 1 |
| 6. Ecosystem and surfaces | 18 | 15 | 0 | 0 | 3 |
| 7. Research and evaluation | 8 | 8 | 0 | 0 | 0 |
| **Total** | **92** | **86** | **0** | **0** | **6** |

Plus the 9 already-ported surfaces in §8, which are marked IMPLEMENTED and
must not be re-implemented.
