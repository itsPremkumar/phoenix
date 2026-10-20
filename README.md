# Phoenix

Phoenix is an independent, Rust-first rebuild of Alpha, guided by the source project and the root-level `PHOENIX — alpha from pyton to rust.txt` specification. The current implementation is an early foundation and does not claim feature parity.

## Current implementation

The Rust workspace contains persistent threads/messages/runs, provider routing, a browser chat surface, a Rust-owned agent loop, and persisted goal/task management APIs. OpenAI-compatible, Anthropic, and Ollama completions can stream provider deltas through `POST /api/threads/{thread_id}/runs/stream` as SSE; the route persists user and assistant messages and emits the run ID before generation. The browser UI still uses the non-streaming route. Active runs can be listed at `GET /api/runs` and cancellation requested at `POST /api/runs/{id}/cancel`; requests are journaled in SQLite and delivered to in-process provider/tool execution. The served chat UI includes a confirmation-based stop control for pending runs. Tasks can be cancelled at `POST /api/goals/{goal_id}/tasks/{task_id}/cancel`: unstarted tasks stop immediately; running tasks retain their lease until the worker observes the journaled request and finalizes cancellation without retrying. Task scheduling includes bounded claims, expiring worker leases, retry limits, and verifier-gated completion. `TaskScheduler::run_worker` provides a bounded SQLite polling loop with lease renewal, cooperative shutdown, retry handling, and completion through an explicit `TaskExecutor`/`TaskVerifier` contract. The opt-in CLI worker (`[orchestrator] enable_subagents = true`) executes persisted tasks through the same `AgentRunner`; `GET /api/agents` lists bounded specialist focus profiles, and a task may set `role` to `researcher`, `planner`, `architect`, `coder`, `reviewer`, or `tester`. Roles guide the prompt and do not add tools or permissions. `POST /api/goals/{goal_id}/plan` accepts a bounded plan with keyed tasks, allowlisted roles, and dependencies; Phoenix validates the DAG and atomically persists the plan and tasks in SQLite. `POST /api/goals/{goal_id}/plan/generate` asks the configured model for a plan, then applies the same validation. Plans can only be added to empty draft/planning goals, and the UI requires explicit operator activation. The worker only claims tasks for active goals. Since the CLI worker has no configured trusted evidence collector, outputs are parked in `verifying`; model prose is never accepted as proof of completion. This is still not full Alpha swarm/bot parity. The workforce slice now ports Alpha's `/api/bots` profile system and the core `/api/swarms` lifecycle. Bots are durable profiles (name, role from the same task-role allowlist, optional display name, model override, department, soul, budget, capabilities/toolsets/skills metadata, max concurrency) with `active|sleeping|suspended|archived` states, pause/resume with a required reason, heartbeat, event journal, inbox and DM endpoints. A durable fleet kill switch (`GET/POST /api/bots/kill-switch`) freezes every new task claim until it is disengaged. Swarms are created in `planning` for an active goal with member bots, `max_concurrency` and an optional `SwarmBudget {max_tasks, flatten [agent] budget fields}`; `start` assigns eligible unassigned goal tasks (role match first, then least loaded), `pause`/`resume`/`cancel` follow the persisted state machine, and settlement classifies attempts as `completed|failed|partial_success|cancelled|budget_exhausted` when no work is in flight. Swarm budget limits (task count, wall clock, tokens, cost) block new claims; a task already running can still overshoot the remaining swarm token/cost balance because provider calls check the run budget, not a swarm meter. The assigned bot selects the execution-time model and merges its budget most-restrictively with the host budget; a bot that is paused, suspended or archived, or a swarm that is `planning`/`paused`, refuses dispatch at both claim and execution time, and assignment never widens tools or permissions. The `message_agent` tool provides DMs and swarm topic posts (`unread|read|acked`, 16000-byte bound), with the sender injected from the run's bot identity rather than model input. The browser workforce panel lists bots and swarms, creates bots, starts/pauses/cancels swarms, acknowledges inbox messages, and engages the kill switch. Still missing from Alpha: declared capability/toolset enforcement, synthesis/consensus and aggregation reports, org chart/cloning/self-modification, strategy modes, memory scopes and reputation telemetry. Model-generated planning and task DAG UI are the first swarm-facing slice; operator review is served. Parked (`verifying`) tasks appear in `GET /api/tasks?state=verifying` (the browser shows a review queue) and are resolved through `POST /api/goals/{goal_id}/tasks/{task_id}/resolve`: accept completes while preserving the recorded result, and reject retries until attempts are exhausted, then fails; every decision is journaled with reviewer/reason/evidence. Provider usage is durable: each provider request reports one observation that is persisted with its run link and folded into run aggregates (tokens in/out, cost, steps) in a single transaction, exposed at `GET /api/usage` and per-thread run history at `GET /api/threads/{thread_id}/runs`. `[agent] budget` limits (tokens, cost, steps, tool calls, wall clock) are checked before every model and tool call, and an exhausted budget fails the run with a `budget.warning` audit event. The agent can call policy-scoped workspace tools: `fs_read`/`fs_list_dir` for configured roots, plus `fs_write` when writes are allowed and `shell_exec` only when `[security] allow_shell = true`, `process_sandbox = "trusted_local"`, and a bounded `[tools] shell_allowlist` are set (explicit argv, cleared environment, bounded output, kill-on-timeout). `trusted_local` is not OS isolation; no OS sandbox backend is available. Run events can be replayed with `GET /api/runs/{run_id}/events/stream` using `Last-Event-ID`. Discovery only advertises tools the policy allows, so denied capabilities are never offered to the model. Interactive tool approval parking/resume now covers multi-call chat batches with in-memory session grants, model auto-review and escalation requests; OS-enforced process isolation, checkpoint/resume, semantic memory features, and most audited Alpha UI features remain incomplete.

The local server drains active HTTP work on Ctrl+C (and Ctrl+Break on Windows; SIGTERM on Unix), with a 30-second shutdown deadline. Runs left in flight by an earlier process are reconciled at startup: each non-terminal run becomes `failed` (or `cancelled` when a stop had been requested) with a `run.recovered` audit event, so `GET /api/runs` never reports ghost work.

The reusable plugin kernel is in [`crates/phoenix-plugins/`](crates/phoenix-plugins/): linked Rust extensions can register typed services and policy-governed tools under explicit grants, deterministic dependencies and reversible lifecycle cleanup. The CLI mounts the linked filesystem-tools plugin from TOML settings, and `GET /api/plugins` reports its startup state. SQLite remains the only durable database for this local setup. Provider and broader application capability conversion, external plugin loading, sandboxed WASM, install/upgrade lifecycle and plugin management UI are future work. See [`docs/PLUGIN_SYSTEM_RESEARCH.md`](docs/PLUGIN_SYSTEM_RESEARCH.md) for research and phased design.

The HTTP API can be protected with `[server] api_token = "env:PHOENIX_API_TOKEN"` (or a `file:` secret reference). When configured, all `/api/*` routes require `Authorization: Bearer …`; the local web app asks for the token and retains it only for the browser session.

**Identity and ownership** live in [`crates/phoenix-identity/`](crates/phoenix-identity/). With `[auth] enabled = true` every `/api/*` route requires an authenticated principal, resolved from a personal access token, a browser session cookie, or the static service token. Passwords are hashed with Argon2id; session and personal access tokens are stored only as keyed hashes, and the session signing key is generated on first use and persisted in the database. The role policy is compiled from configuration and fails closed: an unknown role, resource, or action is a configuration error rather than a silent allow, and a scoped token may only narrow its owner's permissions. `phoenix auth init` creates the first owner account and claims any resources that predate identity, so an existing installation is never orphaned; `phoenix auth {status,login,token,tokens,revoke,whoami}` manages accounts and tokens from the terminal, and `GET/POST /api/v1/auth/*` plus `GET/PUT /api/user-profile` expose the same surface over HTTP. Owned resources (threads, goals, tasks, bots, swarms, memories) carry an `owner_id`; a resource belonging to another account answers `403`, and a missing one answers `404`. The CLI still refuses non-loopback binds: network exposure needs a threat-reviewed deployment profile on top of the ownership checks.

Local workspace memory is available at `GET/POST /api/memory` and `DELETE /api/memory/{id}`; the browser can create, search and remove memories. Agent turns retrieve a small, scoped SQLite result set as bounded untrusted context. Expiry follows `[memory].retention_days` and expired rows are pruned at startup. Optional background review can propose durable memories; proposals are stored in SQLite and require approval by default. Review them with `phoenix memory pending`, `phoenix memory approve <proposal-id>`, or `phoenix memory reject <proposal-id>`. Set `[learning] memory_write_approval = false` only if background-learned memories should be written without review. User/project isolation, semantic embedding configuration, Alpha's richer memory tiers, and retrieval quality benchmarks are still incomplete.

**Self-evolution** lives in [`crates/phoenix-evolution/`](crates/phoenix-evolution/). It measures one of Phoenix's own artifacts — a `SKILL.md`, a prompt section or a tool description — against a fixed evaluation dataset, proposes rewrites in light of the failures it observed, and keeps a rewrite only when it measurably beats the current version. A candidate is never trusted because a model said it was better: it must score above the baseline on the same holdout split, pass every constraint, and be approved before it can go live. The previous version is always kept, so a promotion can be undone. Generated text is never executed, the history is immutable and restart-survivable, and private session transcripts are refused unless `allow_session_history` is explicitly enabled. Configure it under `[evolution]` in `phoenix.toml`; launch it with `phoenix evolution start --kind skill --name <skill> --dataset-source golden --dataset <file.json>`, and monitor it with `phoenix evolution list|show|candidates|report`. The same operations are available over HTTP at `/api/evolution`. See [`docs/architecture/self-evolution.md`](docs/architecture/self-evolution.md), [`docs/research/hermes-self-evolution-analysis.md`](docs/research/hermes-self-evolution-analysis.md) and [`docs/self-evolution-feature-parity.md`](docs/self-evolution-feature-parity.md).

See [`docs/FEATURE_PARITY_MATRIX.md`](docs/FEATURE_PARITY_MATRIX.md), [`docs/ROOT_PROMPT_ACCEPTANCE.md`](docs/ROOT_PROMPT_ACCEPTANCE.md), [`docs/ALPHA_BACKEND_ANALYSIS.md`](docs/ALPHA_BACKEND_ANALYSIS.md), and [`docs/KNOWN_ISSUES.md`](docs/KNOWN_ISSUES.md) for current status and backend priorities.

## Run locally on Windows

1. Install Rust using rustup and open PowerShell in the Phoenix directory.
2. Copy `phoenix.toml.example` to `phoenix.toml` and configure a provider/model. Credentials can use `env:VARIABLE_NAME`.
3. Configure a workspace root and grant `tools.register` to `phoenix.tools.filesystem` to expose filesystem tools. The tool path jail and policy still restrict access to configured roots. Writes require `[security] read_only = false`; the jailed tools then include `fs_write` and `apply_patch` (Codex-style `*** Begin Patch` blocks with add/update/delete/move hunks). Shell execution additionally requires `[security] allow_shell = true`, a non-empty `[tools] shell_allowlist` of bare executable names, and an explicit `process_sandbox` mode: `"trusted_local"` (reduced-trust local execution, not isolation) or `"os_enforced"` (the real backend: an unprivileged restricted-token sandbox on Windows, `bwrap` on Linux, seatbelt on macOS — detected by `phoenix sandbox status`, rejected fail-closed when missing, and then applied to every spawn or refused before it starts). Enabling shell also exposes `exec_command`/`write_stdin`, which run allowlisted programs as long-lived managed sessions (pipes by default, a PTY with `tty: true`) with session ids, bounded output and an interrupt path, backed by `crates/phoenix-unified-exec`. `[security] sandbox_mode`/`sandbox_writable_roots`/`sandbox_deny_read`/`sandbox_network_access` shape what contained children may touch, and `sandbox_allowed_hosts` starts the default-deny local proxy children are pointed at.
4. To opt into task execution and model-invoked specialist delegation, set `[orchestrator] enable_subagents = true`, choose `max_concurrency` (1–128), and set `max_delegation_depth` (0–4, default 2) in `phoenix.toml`. Depth 0 disables delegated-agent tools; each edge from a parent to a child counts as one level. Specialists support synchronous `delegate_to_<bot>` and `transfer_to_<bot>` calls, plus asynchronous `spawn_subagent_to_<bot>` followed by `list_subagents`/`collect_subagent`; each child is a persisted run with bounded progress and final result. Create a goal and submit a task graph to `POST /api/goals/{goal_id}/plan`, then review and set its state to `active`; with the current no-evidence verifier, task outputs stay in `verifying` until you resolve them in the browser review queue (or via the resolve API). The workforce panel (or `POST /api/bots` and `POST /api/swarms`) can create persistent bots, attach them to an active goal's swarm, and start it; the kill switch freezes all new claims.
5. Optionally set `[agent] budget` limits (for example `max_total_tokens`, `max_cost_micros`, `max_steps`, `max_tool_calls`, `max_wall_clock_secs`) to bound every run.
6. Run `cargo run -p phoenix-cli`.
7. Open `http://127.0.0.1:8181`.

Non-interactive turns run through the same persisted lifecycle without the server:

- `cargo run -p phoenix-cli -- exec "fix the failing test"` prints one assistant reply; a positional prompt, `-` for stdin, or piped stdin all work (piped stdin is appended as a `<stdin>` block).
- `--json` streams Codex-style JSONL events (`thread.started`, `turn.started`, agent-message `item.started|updated|completed`, tool-call items (`command_execution`, `file_change` for `fs_write`/`apply_patch`, `mcp_tool_call`), `turn.completed` with usage, `turn.failed`, `error`); `-o FILE` writes the final message; `--ephemeral` runs on a temporary database; `-C DIR` selects the working root; `-m` selects a configured model; `--strict-config` rejects unrecognized top-level configuration keys.
- `exec resume` continues a recorded thread by id or title (`--last` picks the newest session, `--all` disables workspace filtering; without a prompt it prints the session summary), and `exec fork` clones a recorded thread's messages into a new session. `--output-schema FILE` requires the final message to be JSON conforming to a bounded JSON Schema subset before `turn.completed` is reported.
- `exec review --uncommitted` (or `--base BRANCH`, `--commit SHA [--commit-title TITLE]`, or custom instructions) collects a bounded git diff and runs one review turn; the diff is embedded in the prompt so read-only runs without shell access still work.
- Each turn that edits files through `apply_patch` accumulates a git-renderable turn diff and persists it as a `turn.diff` event; human exec output prints the diff to stderr when it changes (JSONL stays quiet, like Codex). `phoenix apply TASK_ID [-C DIR]` applies a task's stored turn diff to the current repository with `git apply --3way`, reporting git's applied/skipped/conflict counts and its output on failure.
- Every tool dispatch runs through one typed lifecycle: a `ToolInvocation` (call id, arguments, approval state, cancellation token) produces a `ToolOutcome` (policy decision, approval state, bounded output, committed patch delta). Denied and approval-pending calls never reach the tool body; cancelling a running call aborts it with Codex's per-tool abort output (`exec_command` reports its `Wall time:` variant, other tools `aborted by user after ...`), and the interrupted call keeps a terminal transcript entry.
- Interruption is item-level and Codex-shaped: Ctrl-C in `phoenix exec` (or `POST /api/runs/{id}/cancel` in the served API) cancels the active run — repeated signals are idempotent, a signal before the run exists is applied when it starts — aborted commands keep their Codex abort output, calls rejected before running render as `declined` items, and an interrupted turn records the `<turn_aborted>` marker for the next request (hidden by the browser UI, `[agent] interrupt_message` default true), prints `turn interrupted`, and exits 0 without a JSONL turn event. Durable `exec_command` sessions survive the abort, matching Codex.
- Execpolicy `.rules` files add per-command decisions for `shell_exec`/`exec_command`: operator (system) rules always apply, user and project (`<cwd>/.phoenix/rules`) rules load unless `--ignore-rules` is passed. Any matching rule replaces the risk heuristic with the strictest decision (`allow < prompt < forbidden`) — a `forbidden` rule denies the call before any process starts, a `prompt` rule parks it through the normal approval flow, and operator denials stay terminal. `phoenix execpolicy check -r FILE... -- CMD...` (hidden) prints the matched rules and effective decision as JSON.
- Approval-required calls park as exact, call-bound requests and resume after a one-time or session-scoped decision; session grants are in-memory per thread and are never persisted, and operator denials or forbidden rules stay terminal regardless. Safe calls in a multi-call batch run first, the first approval-required call parks the run, and the remaining calls record deferred results the model re-issues after the decision. `phoenix exec --approve-for-me` (alias `--not-so-yolo`, conflicts with `--sandbox` and `--dangerously-bypass-approvals-and-sandbox` like Codex) routes approvals through a bounded model reviewer that must answer strict JSON (`approve`/`approve_for_session`/`deny`) and fails closed as a stated denial on any unparseable answer. `shell_exec` and `exec_command` accept Codex's `sandbox_permissions` argument: `require_escalated` parks the call even when policy allows the command unless the session holds an escalation grant, and the `request_permissions` tool asks for `escalated_shell` and records that grant once approved.
- `phoenix doctor [--json]` checks configuration load, the SQLite database, workspace-root jails, default-model wiring, and the server bind; failures exit non-zero. `phoenix completion bash|zsh|fish|powershell` prints a clap-generated completion script.
- `-s/--sandbox` accepts `read-only`, `workspace-write`, and `danger-full-access`. `read-only`/`workspace-write` select OS-enforced containment with the matching scope (read-only also hides write tools and wins over configuration); `danger-full-access` is the one flag that explicitly drops to `trusted_local` and warns, leaving tool policy and allowlists in force. `--dangerously-bypass-approvals-and-sandbox` disables approval prompts with a loud warning, and every bypass/danger flag writes a `security.override` audit event into the run.
- `-i/--image FILE` attaches an image (PNG, JPEG, GIF, WebP; 8 MiB each) to the prompt as an inline part, and `-c/--config key=value` overrides a configuration value for one run (`-c security.read_only=true`); `-p/--profile NAME` layers a `[profiles.NAME]` section (or `$PHOENIX_HOME/NAME.config.toml`) over the base configuration, `--add-dir DIR` widens the path jail for one invocation, and `--oss`/`--local-provider ollama|lmstudio` select a keyless local provider.
- `phoenix tui` is the terminal interface: it runs real turns with streaming output, answers approvals from the keyboard (`y`/`n`), interrupts the active turn with Ctrl-C, and documents its keys in [`docs/TUI.md`](docs/TUI.md).
- `phoenix sandbox status|setup|uninstall|run` inspects and drives the OS-enforced sandbox; `phoenix app-server` speaks newline-delimited JSON-RPC 2.0 over stdio for editor integrations; `phoenix mcp list|call` inspects the configured MCP servers; `phoenix models list` prints the model catalog; `phoenix login`/`logout` manage the local credential store (`api_key = "phoenix-auth:PROVIDER"`); `phoenix trace THREAD_ID`, `phoenix threads list|show` and `phoenix board post|list` inspect persisted history, threads and the inter-agent board; `phoenix worktree create|list|remove` manages git worktrees and `phoenix exec --worktree NAME` runs a turn in a throwaway checkout.
- The interop layer adds an MCP client (remote tools appear as `mcp.<server>.<tool>`) and an MCP *server* (`phoenix mcp serve` lets another agent call Phoenix's own tools), a SKILL.md skills loader (a bounded index in the system prompt plus a `skill` tool that also accepts the skill's aliases), pre/post tool and turn hooks (a hook may block a call; a failing hook is reported and the run continues), `memory_read`/`memory_write` tools, transcript-derived history compaction with a keep-recent window, per-request context fragments, an opt-in `web_search` tool, an OTLP/HTTP JSON usage export (`[observability] otlp_endpoint`), and a guardian review that must approve a scheduled task — and every approval request — before it can continue.
- The model can explore a workspace it does not know: `fs_find` searches for files by name (fuzzy, build directories skipped), `fs_grep` searches their contents with a regular expression, `view_image` lets it look at a local picture, and `update_plan` lets it publish the plan it is following. `phoenix watch [PATH...]` reports workspace changes.
- `phoenix features` reports the *effective* state of every capability (enabled, available or unavailable) from the configuration and the detected backends, together with the key that controls it.
- `phoenix plugins list` prints the linked plugin catalog, and `phoenix app-server` speaks the JSON-RPC protocol for editor integrations (with `--print-startup-config` for one-shot discovery, `--client` for a scripted round-trip and `--daemon SOCKET` for a long-lived server). `phoenix exec --ide-context FILE` injects the editor's context (the open files, the selection, the diagnostics) as untrusted reference data.
- The remaining Codex product surfaces have recorded decisions: image generation is implemented (the OpenAI-compatible `/v1/images/generations` contract plus the opt-in `image_generate` tool), and the cloud, ChatGPT-account, voice/realtime and code-mode surfaces are excluded with a rationale in [`docs/CODEX_PARITY_PROGRAM.md`](docs/CODEX_PARITY_PROGRAM.md) §14.1.
- `phoenix features` lists capability status; the full Codex-parity ledger, including the documented divergences and the surfaces that are deliberately excluded, lives in [`docs/CODEX_PARITY_PROGRAM.md`](docs/CODEX_PARITY_PROGRAM.md).

The listener defaults to loopback. Do not expose Phoenix to an untrusted network because HTTP authentication and owner isolation are not implemented.

## Build and checks

- Build: `cargo build --workspace`
- Compile-check: `cargo check --workspace`
- Workspace tests: `cargo test --workspace`
- Focused agent/tool/storage tests: `cargo test -p phoenix-agent -p phoenix-tools -p phoenix-storage`

These commands do not establish Alpha parity. Optional services and incomplete features are listed in the parity and acceptance documents.

## The Hermes Agent parity program

Phoenix is porting the capabilities of the [Hermes Agent](https://github.com/NousResearch/hermes-agent) reference (MIT, © 2026 Nous Research). The program is locked in [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](docs/HERMES_AGENT_PARITY_PROGRAM.md), the row-by-row ledger is [`docs/HERMES_AGENT_FEATURE_MATRIX.md`](docs/HERMES_AGENT_FEATURE_MATRIX.md), and the source analysis is [`docs/research/hermes-agent-analysis.md`](docs/research/hermes-agent-analysis.md).

What has landed so far:

- **Toolsets and the tool-search bridge.** Tools are grouped into named toolsets that an operator selects, and the deferrable tools can be replaced by three discovery tools (`tool_search`, `tool_describe`, `tool_call`) so the model is not sent a catalogue it does not need. The bridge inherits the inner tool's risk, so a destructive tool reached through it still needs an approval.
- **The learning loop.** A background review fork that may gather sources with read-only tools before it proposes; the `/learn` prompt that turns an experience into a skill; a curator that archives (never deletes) stale, unpinned, agent-managed skills and takes a recoverable backup first; an append-only skill ledger; curated `MEMORY.md` and `USER.md` files; and the learning graph.
- **The session search.** An FTS5 index over the agent's own past conversations, and a `session_search` tool that makes no LLM calls: every result is a real transcript row.
- **Provider profiles.** A provider is described by data — a TOML stanza saying where it lives, how it authenticates and which wire protocol it speaks — so a new provider is not a new Rust function.
- **Two-layer compaction.** Old tool results are pruned first, without a model call, because they are most of the bulk and the cheapest thing to lose. Only what is left is summarized, and the head and the tail survive verbatim.
- **Scheduled jobs.** A schedule is a duration, an every-phrase, a cron expression or a one-shot instant. A job fires at most once per occurrence, even across a restart.
- **The persistent goal loop.** A goal outlives a turn: an auxiliary-model judge decides whether it is satisfied, and if it is not the agent takes another turn. The judge is fail-open, so a broken judge cannot end a goal that is not finished.
- **Batch delegation.** A delegation may carry a batch of tasks. The tasks that share a group are reported together, and a failed child is reported rather than dropped.
- **Execution environments.** The shell tools run in the local machine or in a container, behind one trait. A container is created once and reused, and its network is off unless the operator turns it on.
- **External plugins.** A plugin that runs as its own process, not as a library in the server's address space. A `dylib` cannot be revoked once it is loaded; a process can be killed, and the tools it exposes go through the same policy as Phoenix's own. The catalog pins each entry by the SHA-256 of its source tree.
- **The evaluation harnesses.** Not unit tests: experiments that measure properties nobody can see from the outside. The compaction recall harness takes a real transcript, generates questions about the region compaction is about to summarise away, compacts, and asks a fresh model the questions with only the post-compaction context. They run against the live system at `/api/diagnostics/evals`.
- **A clarification tool.** The agent can ask the user a question and wait for the answer. The run parks the way an approval parks, and the operator's note on the decision *is* the answer.
- **A web extractor.** A search that cannot be followed is a list of titles. The page is fetched, its HTML is reduced to readable text, and a URL that points at a private address is refused.
- **A credential pool and an auxiliary routing chain.** A provider with one key has one point of failure, so the pool steps over the failing ones. Compaction, the approval reviewer and the goal judge are side tasks, not the conversation: they get their own route, and a failure in one cannot fail the turn.
- **A React browser application.** Seven pages, a chat that streams over SSE instead of polling, and a login surface. It is built with `npm run build` in `apps/web` and served from disk, so a frontend rebuild does not need a server rebuild.
- **The Agent Client Protocol.** `phoenix acp` speaks ACP over stdio, for editor integrations.

The surfaces are `phoenix learn`, `phoenix jobs`, `phoenix acp`, `phoenix models providers`, and the HTTP routes `/api/toolsets`, `/api/tools/visible`, `/api/sessions/search`, `/api/learning/graph`, `/api/jobs`, `/api/threads/{id}/goals` and `/api/diagnostics/evals`.

The external plugins live in the plugin directory (`$PHOENIX_PLUGIN_DIR`, or `phoenix/plugins` under the Phoenix home). Each is a directory with a `plugin.toml` and a command that speaks the host protocol over stdio.

## Skill library and background learning

Phoenix keeps an agent-managed skill library inspired by the Hermes learning loop. The agent can save a reusable workflow with `skill_manage`, revise a skill only when the content hash it read is still current, and track skill use. Skills can be pinned, archived, restored, and curated when stale. Archives are recoverable; curator passes are explicit, only Phoenix-owned user/workspace skill directories are managed, and hand-written skills must be explicitly adopted before curation.

Runtime mutations require operator approval by default. Configure `[skills] write_approval = false` to allow foreground `skill_manage` writes immediately. Optional `[learning] background_review_enabled = true` reviews completed turns and stages new-skill and memory proposals for manual review; `[learning] curator_enabled = true` schedules archival of stale, unpinned, agent-managed skills. Background review and curation are disabled by default. Memory writes remain approval-gated by default even when background review is enabled.

```powershell
phoenix skills list --workspace .
phoenix skills pending --workspace .
phoenix skills approve <proposal-id> --workspace .
phoenix skills reject <proposal-id> --workspace .
phoenix skills adopt my-skill --workspace .
phoenix skills pin my-skill --workspace .
phoenix skills curate --stale-days 180 --workspace .
phoenix skills restore <archive-id> --workspace .
phoenix memory pending
phoenix memory approve <proposal-id>
phoenix memory reject <proposal-id>
```

The runtime tool supports `list`, `create`, `update`, `adopt`, `pin`, `unpin`, `archive`, `restore`, and `curate`. `update` requires `expected_sha256` from the current listing. The library uses `.phoenix-skill-library.json` in each owned skill root for usage and pin state and `.archive/` for recoverable archived skills. The optional post-turn reviewer stages new skill proposals in `.pending/`, and the optional curator archives stale unpinned Phoenix-managed skills on a schedule.

The bounded, approval-gated skill optimizer is `phoenix evolution` (see [`docs/architecture/self-evolution.md`](docs/architecture/self-evolution.md)): it runs a fixed JSONL dataset through the configured model, scores outputs with a rubric judge, generates bounded candidates, and stores the experiment in Phoenix's configured SQLite database. Promotion and rollback are explicit commands. Evaluation data must be user-curated JSONL with `task_input`, `expected_behavior`, and `split` (`train`, `validation`, or `holdout`). Candidates must preserve the skill's name and description, satisfy size/path checks, and show a holdout confidence improvement before approval.

## Research, provenance and governance

The tools below are opt-in. Each one reaches outside the process or writes to it, so each one
is advertised only when the operator enabled it.

- **`deep_research`** answers a question in five bounded stages — discovery, specific
  evidence, adversarial contradiction, fact verification, synthesis — and reports the gaps
  it found instead of filling them in. Every source carries a deterministic `[S1]`-style
  anchor and a status (`verified`, `unsupported`, `unverified`, `not_checked`); a claim whose
  anchor no source carries is reported as unsupported. The report is written under
  `.phoenix/outputs/<thread>/`. Enable it with `[tools] deep_research = true`.
- **`code_index`** answers "where is this defined" without pulling a file into the context
  window: the name, the kind, the signature, the `path:line` and the one-line documentation
  above it. A function body is never returned.
- **`capability`** reports what this runtime holds — the tools, the skills, the MCP servers,
  the models, the bots, the capabilities, the plugins, the memory and the goals. A registry
  that could not be read reports a null count, never zero. The same view is over HTTP at
  `GET /api/intelligence/inventory`.
- **`mixture`** asks the same question of every model in `[tools] mixture_models` and reports
  each answer as a perspective. A model that could not answer is reported as a failed
  perspective with its reason, never dropped, and secrets and private data are redacted
  before the answers are reported.
- **`checkpoint`** takes a git shadow checkpoint before a risky change: a commit on
  `refs/phoenix-checkpoints/<id>` that never moves a branch, never stages anything and never
  changes the working tree. A restore overwrites the working tree, so it is held for an
  explicit approval.

The same surfaces are available from the terminal and over HTTP:

```powershell
phoenix artifacts <path>          # the lineage of a file: every write and its digest
phoenix checkpoint create <id> --message "before the risky edit"
phoenix checkpoint list
phoenix checkpoint diff <id>
phoenix checkpoint restore <id>
phoenix effects list               # the side effects that are not accounted for
phoenix effects reconcile <id> ok --note "checked by hand"
```

`GET /api/artifacts?path=…`, `GET /api/checkpoints`, `GET /api/side-effects` and
`GET /api/side-effects/summary` expose the same state over HTTP. The side-effect journal
records a call that may have changed something outside the process *before* it runs, and a
call that was in flight when the process stopped stays `unknown` until a human records a
verdict: it is never retried automatically, because a call whose outcome is unknown may
already have taken effect.

`POST /api/webhooks/github` starts a turn for a GitHub event. The payload is verified with
the configured shared secret (HMAC-SHA256) before it is read, the event is narrowed to the
operator's list, and the endpoint stays closed while no secret is configured.

## Architecture and research

- [`docs/PHOENIX_ARCHITECTURE.md`](docs/PHOENIX_ARCHITECTURE.md) — crate and service boundaries.
- [`docs/ALPHA_FEATURE_PARITY.md`](docs/ALPHA_FEATURE_PARITY.md) — the ledger that maps every capability in Alpha's own feature list onto Phoenix.
- [`docs/ALPHA_FEATURE_INVENTORY.md`](docs/ALPHA_FEATURE_INVENTORY.md) — source reference map.
- [`docs/ALPHA_ARCHITECTURE_AUDIT.md`](docs/ALPHA_ARCHITECTURE_AUDIT.md) — porting findings.
- [`docs/RUST_VS_PYTHON_DECISIONS.md`](docs/RUST_VS_PYTHON_DECISIONS.md) — language boundaries.
- [`docs/LANGUAGE_BOUNDARIES_REPORT.md`](docs/LANGUAGE_BOUNDARIES_REPORT.md) — detailed Rust, Python, TypeScript, PowerShell and data-format analysis.
- [`docs/STORAGE_ARCHITECTURE_PLAN.md`](docs/STORAGE_ARCHITECTURE_PLAN.md) — database and storage inventory, responsibilities, deployment profiles, and rollout plan.
- [`docs/ALPHA_BACKEND_ANALYSIS.md`](docs/ALPHA_BACKEND_ANALYSIS.md) — source-grounded backend assessment and build order.
- [`docs/IMPLEMENTATION_ROADMAP.md`](docs/IMPLEMENTATION_ROADMAP.md) — phased implementation plan.
- [`docs/PLUGIN_SYSTEM_RESEARCH.md`](docs/PLUGIN_SYSTEM_RESEARCH.md) — Alpha/DeepSeek Harness research, plugin security boundaries, current kernel and follow-on phases.
- [`docs/CODEX_RUST_RESEARCH.md`](docs/CODEX_RUST_RESEARCH.md) — official Codex Rust workspace and Apache-2.0 license research, plus the bounded-output pattern adapted for Phoenix.
- [`docs/CODEX_PARITY_PROGRAM.md`](docs/CODEX_PARITY_PROGRAM.md) — locked Codex-parity program: pinned reference, phase map, Phase 1 headless-CLI inventory, and provenance rules.
- [`docs/research/hermes-self-evolution-analysis.md`](docs/research/hermes-self-evolution-analysis.md) — the Hermes Agent Self-Evolution reference: what it implements, what it only plans, and the licensing review.
- [`docs/architecture/self-evolution.md`](docs/architecture/self-evolution.md) — how Phoenix's self-evolution subsystem works.
- [`docs/implementation/self-evolution-migration.md`](docs/implementation/self-evolution-migration.md) — the implementation and migration record, with every deviation from the reference.
- [`docs/testing/self-evolution-benchmarks.md`](docs/testing/self-evolution-benchmarks.md) — the test inventory and the benchmark procedure.
- [`docs/security/self-evolution-security-and-rollback.md`](docs/security/self-evolution-security-and-rollback.md) — the safety invariants and the rollback path.
- [`docs/self-evolution-feature-parity.md`](docs/self-evolution-feature-parity.md) — the feature-parity matrix against the reference.
- [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](docs/HERMES_AGENT_PARITY_PROGRAM.md) — the locked Hermes Agent parity program: the learning loop, the toolset and tool-search model, delegation, compaction, providers, the scheduler, the plugin ecosystem and the product surfaces, in eleven phases.
- [`docs/HERMES_AGENT_FEATURE_MATRIX.md`](docs/HERMES_AGENT_FEATURE_MATRIX.md) — the row-by-row Hermes Agent feature ledger, with the evidence rule that a row is only `IMPLEMENTED` when a test or a recorded run proves it.
- [`docs/research/hermes-agent-analysis.md`](docs/research/hermes-agent-analysis.md) — the Hermes Agent source analysis: what the reference actually implements, what it only advertises, and the porting notes.

Python remains optional and is not required by the current runtime. Phoenix will reuse and adapt Alpha's Next.js/React/TypeScript frontend while Rust owns backend and agent behavior. PowerShell may support Windows installation and operations.

