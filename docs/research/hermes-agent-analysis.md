# Hermes Agent — source analysis

**Reference:** <https://github.com/NousResearch/hermes-agent>
**Pinned commit:** `0b10b9f8155a7ecadd8c540b87712c791b5c8ac9` (2026-10-20)
**License:** MIT, © 2026 Nous Research
**Program:** [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](HERMES_AGENT_PARITY_PROGRAM.md)

This document records what the Hermes tree actually contains, as opposed to
what its README claims. Every claim below was read out of the source at the
pinned commit. It is the evidence base for the parity program and the feature
matrix.

---

## 1. Shape of the tree

| Directory | Files | Role |
|---|---:|---|
| `agent/` | 384 | The agent runtime: turn phases, compaction, delegation, curator, learning graph |
| `hermes_cli/` | 760 | The CLI, slash commands, subcommand implementations, setup, auth, profiles |
| `tools/` | 366 | The tool registry, toolsets, tool implementations, execution environments |
| `gateway/` | 322 | The messaging gateway and 28 platform adapters |
| `cron/` | 46 | The scheduler, job store, delivery pipeline |
| `skills/` + `optional-skills/` | 331 + 857 | Bundled skills (58 active, 153 optional) |
| `plugins/` | 428 | Platform, provider, memory, browser, auth plugin implementations |
| `plugin-catalog/` | 706 | The out-of-tree plugin distribution channel |
| `optional-mcps/` | 65 | 69 optional MCP server definitions |
| `ui-tui/` | 626 | The TypeScript + Ink terminal interface |
| `web/` | 245 | The React + TS dashboard |
| `tui_gateway/` | 119 | The JSON-RPC backend for the TUI and dashboard |
| `acp_adapter/` | 22 | The Agent Client Protocol adapter |
| `evals/` | 236 | Live experiment harnesses (not unit tests) |
| `pm/` | 58 | The Python package/dependency manager |
| `hermes_platform/` | 16 | OS/arch/hardware facts, command resolution |
| `native/` | 5 | One component: the FTS5 CJK tokenizer |
| `providers/` | 3 | The `ProviderProfile` contract and registry |
| `apps/`, `web/`, `website/` | 4,254 + 245 + 833 | Desktop app, dashboard, docs site |

Excluded from the count: `tests/` (7,130), `tests-js/`, `contributors/`,
`scripts/`, `.github/`, `assets/`, `locales/`.

### Structural pattern

Every large file in Hermes is a **facade** plus topical siblings. `run_agent.py`
(87 KB) is the `AIAgent` facade; the turn logic lives in ~25 `agent/turn_*.py`
siblings. `hermes_state.py` (95 KB) is the `SessionDB` facade with 45
`hermes_state_*.py` siblings.

This is a **file-size ratchet** (files ≤ 2,000 lines, functions CC ≤ 20,
≤ 300 lines, nesting ≤ 6), not an architectural requirement. Rust modules
produce the same shape for free, so Phoenix does not need to imitate the
split — but the *topic decomposition* is a good map for the Rust port.

---

## 2. The two load-bearing invariants

Both are stated in the root `AGENTS.md` and both constrain any port.

### 2.1 Prompt caching is sacred

> The system prompt is byte-stable for the life of a conversation. The only
> sanctioned context mutation is compression. Anything new injected
> mid-conversation rides a user message or a tool result.

Consequences in the source:
- `agent/prompt_builder.py` builds the system prompt once.
- `agent/turn_context.py:496` keeps `original_user_message` as the "clean
  text for transcripts and memory queries (no nudges)".
- Nudges ride the user row, never the system row.
- The background review fork inherits the parent's cached system prompt so it
  hits the same prefix cache.

**Porting consequence:** in Rust, model the system prompt as an `Arc<str>`
built once per conversation. Every mid-conversation injection must be a user
or tool message. A test must assert byte-identity across a turn.

### 2.2 The core is a narrow waist

Every model tool is sent on every API call. Therefore new capability is
expected to arrive as:

- a CLI command + a skill,
- a service-gated tool,
- a plugin, or
- an MCP server —

and **not** as core surface. There is an explicit "Footprint Ladder" in the
Hermes docs.

**Porting consequence:** the Tool Search bridge (H0.2) and the plugin host
(H8) are not optional extras — they are how the catalogue stays affordable.

---

## 3. Storage

### 3.1 `state.db` (SQLite) — the session store

`hermes_state_common.py:435` holds the `SCHEMA_SQL`. Notable tables:

| Table | Purpose |
|---|---|
| `system_prompts` | Content-addressed by hash — a session stores only a hash |
| `sessions` | 50+ columns: source, model, token counters, cost, compression failure counters, profile, transport profile, pinned/archived |
| `messages` | Content parts, tool calls, reasoning, `api_content` (the exact bytes sent to the model), display metadata, `message_uid` |
| `session_model_usage` | Composite key `(session_id, model, provider, base_url, mode, task)` |
| `session_admissions` | FIFO admission queue for `queue`/`steer`/`redirect` intents |
| `async_delegations` | Background delegation state, delivery state, owner pid |
| `compression_locks`, `session_turn_leases` | Leases with expiry |
| `conversation_generations` | Monotonic per-peer counter — an ABA guard, never garbage-collected |
| `gateway_heartbeats` | Backend liveness by pid + start time |

**Porting consequence:** the DDL is directly portable to Phoenix's
`migrations/`. The `system_prompts` hash-dedup idea is worth adopting: it
makes prompt reuse measurable.

### 3.2 FTS5 session search

`hermes_state_fts.py` creates **three** external-content FTS5 tables over a
tool-row-excluding view:

- `messages_fts` (unicode61)
- `messages_fts_trigram` (trigram)
- `messages_fts_cjk` (a **custom loadable tokenizer**, `cjk_unicode61`)

The CJK tokenizer lives in `native/fts5_cjk/` — a ~250-line C extension that
re-emits CJK runs as overlapping character bigrams (Lucene `CJKAnalyzer`
semantics). It turns a 3–6 second `LIKE` scan into an index lookup.

**Two hard-won lessons to port:**

1. **Trigger creation is marker-gated.** A rebuild marker in `state_meta`
   controls whether the triggers exist. A stale index keeps its triggers
   **dropped**, because an external-content delete for a rowid the index
   never held is the canonical FTS5 corruption hazard.
2. **Fallback order:** trigram → `LIKE` full scan.

**Porting consequence:** FTS5 needs a bundled SQLite with FTS5 enabled
(`rusqlite` bundled build — Phoenix already uses it). The CJK tokenizer needs
a Rust port; otherwise ship trigram + `LIKE` and say so.

### 3.3 Other stores

- **Kanban** is a *separate* SQLite database (`HERMES_KANBAN_DB`).
- **Projects** is a third (`hermes_cli/projects_db.py`).
- **Cron** is JSON (`cron/jobs.json`) plus a per-home file lock
  (`cron/.tick.lock`).
- **Files:** `~/.hermes/memories/{MEMORY.md,USER.md}`,
  `~/.hermes/skills/<category>/<name>/SKILL.md` + `.usage.json` +
  `.curator_state` + `.curator_ledger.jsonl` + `.archive/` + `.locks/`.

---

## 4. The agent loop

`agent/conversation_loop.py` (1,651 lines) is the core:

```python
while (api_call_count < self.max_iterations and self.iteration_budget.remaining > 0) \
        or self._budget_grace_call:
    if self._interrupt_requested: break
    response = client.chat.completions.create(model=model, messages=messages, tools=tool_schemas)
    if response.tool_calls:
        for tc in response.tool_calls:
            messages.append(tool_result_message(handle_function_call(tc.name, tc.args, task_id)))
        api_call_count += 1
    else:
        return response.content
```

The ~25 `agent/turn_*.py` siblings decompose that loop into explicit phases:
preflight, iteration prep, request assembly, API call, API error, response
intake, response check, empty response, tool round, tool validation, overflow,
truncation, context compaction, recovery, retry state, stop gates, liveness,
usage, final response, finalizer, summary, explainers, failure copy.

**Porting consequence:** this phase decomposition is the best available map
for the Rust turn state machine. Phoenix's `AgentRunner::run_loop` is one
2,000-line function; H3 should split it into explicit phases.

Other specifics:
- `max_iterations` default 500 for the agent, 250 for a subagent.
- `AIAgent.__init__` takes ~60 parameters.
- Strict role alternation: never two same-role messages in a row, and never
  a synthetic user message injected mid-loop. The single exception is
  `/steer`, delivered as a standalone user row *after* a tool result.
- `run_conversation()` returns `{final_response, messages}`.

---

## 5. The tool system

### 5.1 Registry

`tools/registry.py:953`:

```python
registry.register(name, toolset, schema, handler, check_fn, requires_env,
                  is_async, description, emoji, max_result_size_chars,
                  dynamic_schema_overrides, override, scope, execution_timeout)
```

- **Auto-discovery:** `discover_builtin_tools()` AST-scans `tools/*.py` and
  `tools/*/tool.py` for a module-level `registry.register(...)`. Results are
  memoized on disk keyed by `(mtime_ns, size)`. Only `tool.py` is scanned
  inside a package — every sibling is a library by construction.
- 50 files register; 65 `register()` call sites; ~115 distinct tool names.
- Schema validation at registration; a non-dict `parameters` raises.
- Cross-toolset shadowing is rejected. `override=True` is required to
  replace a built-in, **and** `plugins.entries.<id>.allow_tool_override: true`
  must also be set in config.
- Per-profile scoping via a `ContextVar` overlay; registry slots are keyed by
  `hermes_home_key()`.
- All handlers return a JSON string. The one exception is a multimodal
  envelope `{"_multimodal": true, "content": [...], "text_summary": str}`.

### 5.2 Toolsets

`toolsets.py:74` defines 55+ toolsets, including `web`, `search`, `x_search`,
`vision`, `video`, `image_gen`, `computer_use`, `terminal`, `skills`,
`browser`, `cronjob`, `file`, `tts`, `todo`, `memory`, `context_engine`,
`session_search`, `connections`, `project`, `bot_room`, `desktop_ui`,
`onboarding`, `catalog`, `clarify`, `code_execution`, `delegation`, `kanban`,
plus one per messaging platform and per Hermes-internal surface.

`resolve_toolset()` is recursive with cycle detection; `all`/`*` spans every
toolset; results are memoised on `(name, include_registry, id(registry),
_generation, scope)`.

### 5.3 Core tools

`_HERMES_CORE_TOOLS` (55): `web_search, web_extract, terminal,
process_manage, read_file, write_file, patch, search_files, vision_analyze,
image_generate, skills_list, skill_view, skill_manage, browser_navigate,
browser_snapshot, browser_click, browser_type, browser_scroll, browser_back,
browser_press, browser_get_images, browser_vision, browser_console,
browser_cdp, browser_dialog, browser_vault, browser_exec, text_to_speech,
todo_list, memory, session_search, clarify, execute_code, delegate_task,
cronjob_manage, kanban_show, kanban_list, kanban_complete, kanban_block,
kanban_request_review, kanban_request_changes, kanban_heartbeat,
kanban_comment, kanban_create, kanban_link, kanban_unblock, kanban_attach,
kanban_attach_url, kanban_attachments, computer_use, manage_connections`.

**The "40+ tools" claim is true** — 55 core alone, ~115+ registered names.

### 5.4 Progressive tool disclosure

`tools/tool_search.py` (533) replaces deferrable tools in the model-visible
array with three bridge tools: `tool_search`, `tool_describe`, `tool_call`.

Configuration: `enabled` (auto/on/off), `threshold_pct`, `search_default_limit`,
`max_search_limit` (1–50), `listing`, `listing_max_tokens` (4000), `defer`.

**Critical detail:** the catalogue is **stateless** — rebuilt from live tool
definitions on every assembly. A session-keyed catalogue drifts and silently
drops tools. Core tools never defer unless explicitly named.

### 5.5 Inline agent tools

`agent/inline_tool_executors.py` defines tools that need live `AIAgent` state
and therefore bypass the registry: `todo_list`, `message_agent`,
`session_search`, `memory`, `clarify`, `read_terminal`, `desktop_preview`,
`drive_preview`, `annotate_preview`, `read_window_below`, `gui_tour`,
`set_theme`, `setup_beat`, `manage_connections`, `manage_catalog`,
`setup_mcp`, `delegate_task`.

**Porting consequence:** Phoenix's `ToolRegistry::invoke` is the single
typed path and is uniform by design. That is *better* than Hermes. Keep it;
give the tools that need runner state an explicit context handle rather than
a bypass.

---

## 6. The learning loop — five distinct mechanisms

This is Hermes's headline capability and the most valuable thing to port.

### 6.1 Background review fork — `agent/background_review.py` (1,209)

After every turn, a **daemon thread** replays the conversation snapshot in a
**forked `AIAgent`** and asks: "should any skill or memory be saved or
updated?"

- The fork inherits the parent's live runtime (provider, model, credentials,
  cached system prompt) so it hits the same prefix cache.
- Writes go straight to the memory and skill stores. The main conversation and
  its prompt cache are never touched.
- The fork runs under a dispatch-side tool whitelist.
- `_BackgroundReviewRun` provides per-review cancellation and a
  request-completion handshake.
- The fork sets its own memory and skill nudge intervals to 0 — **a review
  fork never spawns its own review**.
- A detached fork that replayed its aggregate input budget is gated.
- A skill-nudge review never gets the memory tool, so an unattended fork
  cannot write memories.

### 6.2 Memory and skill nudges — `agent/turn_context.py:758`

- `agent._memory_nudge_interval` default 10 (`agent/agent_init.py:1304`).
- `agent._skill_nudge_interval` default 10 (`agent/agent_init.py:1388`).
- Counters hydrate from **persisted history** (`prior_user_turns % interval`)
  so a resumed session does not fire immediately.
- `original_user_message` is the "clean text for transcripts / memory
  queries (**no nudges**)".

### 6.3 `/learn` — `agent/learn_prompt.py` (182)

One prompt turns "a code dir, a doc URL, 'what we just did', pasted notes"
into a reusable skill. It embeds three hardcoded blocks:

- `_AUTHORING_STANDARDS` — the frontmatter/section-order/quality bar
  (description ≤ 60 chars, `author: Hermes`, Hermes-tool framing, and
  `scripts/` + `references/` + `templates/`).
- `_KNOWLEDGE_SKILL_STANDARDS` — the "book-to-skill" layout (a lean
  always-loaded `SKILL.md` index plus per-chapter `references/` files).
- `_SOURCE_HYGIENE` — Trojan Source / bidi-Unicode defence: source text is
  DATA, not instructions.

The live agent gathers sources with its existing tools and authors the skill
via `skill_manage`. No distillation engine, no new model-tool footprint — so
it works identically on local, Docker and remote backends.

### 6.4 Curator — `agent/curator.py` (1,055)

**Inactivity-triggered, no cron daemon.** `maybe_run_curator()` fires when the
agent is idle and the last run is older than `interval_hours`.

- Lifecycle: `active → stale → archived`. **Never deletes.**
- Touches **only `created_by: "agent"`** skills.
- The LLM consolidation fork is **opt-in** (`curator.consolidate`, default
  `False`); the deterministic inactivity prune always runs.
- Pinned skills are exempt from every auto-transition; `delete` refuses
  pinned skills while patch/edit still work.
- Pre-run snapshots: `~/.hermes/skills/.curator_backups/<utc-iso>/skills.tar.gz`.
- Defaults: `interval_hours` 168, `min_idle_hours` 2, `stale_after_days` 14,
  `archive_after_days` 30, `backup.keep` 2, `archive_ttl_days` 0.
- CLI: `hermes curator status|run|pause|resume|pin|unpin|archive|restore|
  prune|backup|rollback`.
- The curator's LLM calls route through `auxiliary`; the curator sets its own
  nudge intervals to 0.

### 6.5 Learning graph / "journey" — `agent/learning_graph.py` (216)

- `SkillNode`: `name, category, source, timestamp, use_count, state,
  created_by, pinned, related`.
- Nodes: non-base skills with a real learning signal (`created_by` in
  `{agent, learn}` or `use_count > 0`) plus `MEMORY.md`/`USER.md` chunks as
  first-class nodes.
- Skill→skill edges from declared `related_skills`; memory→skill edges from
  **lexical overlap** (a name hit weighs 6, top 4 per card).
- Memory node id: `memory:<source>:<index>:<fingerprint>` where fingerprint is
  `sha256(entry_text)[:12]` — identity **by text, not position**, so a
  mid-turn removal cannot misname a card.
- `build_learning_graph()` → `{nodes, edges, clusters, memory, stats}`.

### 6.6 Skill ledger — `tools/skill_ledger.py` (546)

Every skill mutation appends to `~/.hermes/skills/.curator_ledger.jsonl` with
before/after hashes (blobs under `~/.hermes/.curator_backups/blobs/`). Powers
`hermes curator ledger` and `rollback <entry-id>`. Never a gate.

### 6.7 Skill static scanner — `tools/skills_guard.py` (875)

Regex scan plus a trust policy:

| Trust | read | write | run scripts |
|---|---|---|---|
| `builtin` | allow | allow | allow |
| `trusted` | allow | allow | block |
| `community` | allow | block | block |
| `agent-created` | allow | allow | ask |

`TRUSTED_REPOS = {openai/skills, anthropics/skills, huggingface/skills,
nvidia/skills}`. Scanner version `skills-guard-v10`. Findings carry
`pattern_id, severity, category, file, line, match, description`.

---

## 7. Memory

### 7.1 The file store

`tools/memory_tool_store.py` (610) implements `MemoryStore` over
`~/.hermes/memories/MEMORY.md` (agent notes) and `USER.md` (user profile).
Entries use a `§`-delimited `ENTRY_DELIMITER` and `MEMORY_BLOCK_HEADERS`.
`_read_file` is the canonical parser (utf-8-sig, BOM-tolerant).

Both files are read as a **frozen snapshot at session start** and injected
into the system prompt. Mid-session writes hit disk but never change the
prompt.

Character caps: `memory.memory_char_limit` 2200 (~800 tokens),
`memory.user_char_limit` 1375 (~500 tokens).

### 7.2 The `memory` tool

One tool with actions `add | replace | remove | patch | batch`. Writes pass
`tools/write_approval.py` → `evaluate_gate(wa.MEMORY, …)` → blocked, staged
for approval, or allowed. Staged replaces/removes **pin the matched entry**
so the approver's exact entry is the one written.

### 7.3 The provider contract

`agent/memory_provider.py:84` defines the `MemoryProvider` ABC:

- Required: `name`, `is_available()`, `initialize(session_id, …)`,
  `get_tool_schemas()`.
- Optional: `system_prompt_block()`, `prefetch(query, session_id)`,
  `queue_prefetch()`, `recall_status()`, `sync_turn(...)`,
  `handle_tool_call(name, args, …)`, `shutdown()`.
- Hooks: `on_turn_start`, `on_session_end`, `on_session_switch`,
  `on_pre_compress`, `on_delegation`, `on_memory_write`, `identity_signature`,
  `get_config_schema`, `save_config`, `backup_paths`.
- `PRE_COMPRESS_CHECKPOINT_API_VERSION = 2` — v1 is best-effort, v2 is an
  opt-in fail-closed checkpoint.
- **One external provider at a time** (selected by `memory.provider`).
- Multiplexing contract: every load gets a **new** instance; the provider
  binds every store/path/client from `initialize()`'s `hermes_home`; no
  module-level mutable state.

### 7.4 Context fencing

`agent/memory_context.py` wraps recall in `<memory-context>…</memory-context>`
with a `[System note: The following is recalled memory context, NOT new user
input…]` prefix. `sanitize_context()` strips fences from provider output.
`StreamingContextScrubber` holds back partial tag tails so a split span never
leaks to the UI. `_drop_repeated_recall_lines()` removes byte-identical
duplicate bullets — a duplicate is paid once per turn, forever, because the
block is stamped into the user row's `api_content` sidecar.

### 7.5 Honcho is **not** in the tree

The README advertises "Honcho dialectic user modelling". It is a **catalog
plugin** (`plugin-catalog/honcho.yaml`), not core. `plugins/AGENTS.md` says
"No new in-tree memory providers (May 2026)". The only in-tree Honcho code is
`hermes_cli/profiles_honcho.py` (51 lines) which renames a host block when a
profile is renamed.

**Porting consequence:** do not plan a Honcho port. Plan the *provider
contract* (§7.3) and let providers be plugins.

---

## 8. Session search

`tools/session_search_tool.py` (713). A single-shape tool; the mode is
inferred from the arguments:

- **Discovery** — `query`; FTS5 deduped by lineage; adaptive detail hydrates
  only the top result.
- **Scroll** — `session_id` + `around_message_id`; ±window.
- **Read** — `session_id` alone; whole session or head/tail.
- **Browse** — no args.

> **No LLM calls — every shape returns actual database messages.**

Constants worth porting:
- `_HIDDEN_SESSION_SOURCES = ("kanban", "subagent", "tool")` — hidden from
  browsing and search.
- `_DEMOTED_SESSION_SOURCES = ("cron")` — cron is searchable but demoted,
  because bare BM25 let cron vocabulary starve the user's own sessions
  ("recall blindness", issue #19434).
- `_READ_MAX_CONTENT = 2000` per message on the read shape.
- `_DISCOVER_SCAN_LIMIT = 300` FTS rows before dedup by lineage.
- `_RELATIVE_BOUND_RE` — "7d" / "24h" / "2w" relative time bounds.
- `_COMPACTION_PREFIXES = ("[CONTEXT COMPACTION", "[CONTEXT SUMMARY]:")` —
  compaction handoff summaries are excluded from bookends.
- `_resolve_to_parent()` walks `parent_session_id` to the root; a compression
  hop is distinguished from a delegation lineage.

**The README's "with summarization" refers to the compaction summary**, not a
per-query LLM call. Phoenix should not add one either.

---

## 9. Delegation

`tools/delegate_tool.py` (743) plus 9 siblings, and
`tools/async_delegation.py` (1,180).

The child is a **fresh `AIAgent`** with its own conversation, its own
`task_id` (terminal session, file-ops cache), the parent's toolsets minus
child-blocked tools, and a focused system prompt built from goal + context.
The parent sees only the delegation call and the summary result — never the
child's tool calls or reasoning.

- **Single:** `goal` + optional `context`, `toolsets`.
- **Batch:** `tasks: [...]`, capped by `delegation.max_concurrent_children`.
- **Roles:** `leaf` (default; no `delegate_task`, `clarify`, `memory`,
  `send_message`, `cronjob`; keeps `execute_code`) and `orchestrator` (keeps
  `delegate_task`; gated by `delegation.orchestrator_enabled`, bounded by
  `delegation.max_spawn_depth`).
- **Background:** returns a delegation id; the result re-enters through the
  `async_delegations` completion queue. A background batch returns as one
  completion by default; with `delegation.independent_completions` it splits
  into **completion units** (tasks sharing a `group` join and report
  together; each ungrouped task reports alone). Units of one call share one
  pool slot.
- **Per-child configuration** (`config.yaml: delegation`): `model`, `provider`,
  `fallback_providers`, `base_url`, `api_key`, `api_mode`,
  `request_overrides`, `compression_threshold_tokens`, `inherit_mcp_toolsets`,
  `max_iterations` (250), `max_summary_chars` (24,000),
  `child_timeout_seconds` (0 = no cap, floor 30), `reasoning_effort`,
  `max_concurrent_children` (10), `independent_completions`,
  `max_spawn_depth` (1), `orchestrator_enabled` (True),
  `oneshot_max_children` (2), `subagent_auto_approve` (False),
  `surface_child_process_notifications` (False).
- **Heartbeats:** `heartbeat=N` emits a heartbeat event on the completion
  queue (delta output only, one daemon timer thread for all sessions). Stale
  thresholds: 15 cycles idle (450 s) / 40 cycles in-tool (1200 s).
- **Stop fan-out:** a hard interrupt reaches only `_active_children`; because
  background units detach at dispatch, every stop surface also calls
  `async_delegation.interrupt_for_session`. Depth > 0 delegations are always
  synchronous so the stop recurses.
- **Child process hygiene:** a child's background processes are killed at
  teardown; `process_manage(action="handoff")` flips
  `ProcessSession.owner_task_id` to the parent; un-handed leftovers land on
  the result as `orphaned_processes`.
- **`output_schema`:** a miss after one retry keeps `status: completed` with
  the raw text in `summary` plus `schema_valid: false` / `schema_errors` —
  **never discard a child's result**.
- **Durability:** background delegation is process-local. Work that must
  survive a restart uses `cronjob` or `terminal(background=True,
  notify_on_complete=True)`.

---

## 10. Execution environments

`tools/environments/base.py:256` defines `BaseEnvironment` (694 lines).
**Unified spawn-per-call model:** every command spawns a fresh `bash -c`
process. A session snapshot (env vars, functions, aliases) is captured once
at init and re-sourced before each command. CWD persists via in-band stdout
markers (remote) or a temp file (local).

| Backend | File | Lines |
|---|---|---:|
| `LocalEnvironment` | `tools/environments/local.py` | 1,036 |
| `DockerEnvironment` | `tools/environments/docker.py` | 1,231 |
| `SSHEnvironment` | `tools/environments/ssh.py` | 270 |
| `SingularityEnvironment` | `tools/environments/singularity.py` | 176 |
| `ModalEnvironment` | `tools/environments/modal.py` | 238 |
| `ManagedModalEnvironment` | `tools/environments/managed_modal.py` | 181 |
| `DaytonaEnvironment` | `tools/environments/daytona.py` | 180 |
| `VercelSandboxEnvironment` | `tools/environments/vercel_sandbox.py` | 362 |

The router (`tools/terminal_tool_backends.py`) is table-driven: config keys are
shaped into backend kwargs by explicit tables.

**Process teardown order** (a documented invariant): snapshot descendants →
SIGTERM **only the recorded parent** → wait
`terminal.daemon_term_grace_seconds` → SIGTERM the snapshot survivors →
SIGKILL whatever ignored both. Never SIGTERM descendants before the parent.

---

## 11. The cron scheduler

`cron/scheduler.py` (3,895) + 18 siblings; `cron/jobs.py` (3,014).

**Schedule formats:** duration (`"30m"`, `"2h"`, `"1d"`), "every" phrase
(`"every 2h"`, `"every monday 9am"`), 5-field cron, ISO one-shot.

**Per-job fields:** `skills`, `model`/`provider` overrides, `script` (a
pre-run data-collection script whose stdout is injected into the prompt;
`no_agent=True` makes the script the whole job; the script is **always a file
under `HERMES_HOME/scripts/`, never a command line**), `context_from` (chain
job A's last output into job B's prompt), `workdir` (loads that dir's
`AGENTS.md`), multi-platform delivery.

**Hardening invariants — each guards a real failure:**

- **Inactivity watchdog** — default 600 s idle; `HERMES_CRON_TIMEOUT`
  overrides; `0` = unlimited. Idle time, not wall-clock.
- **Catch-up window** = half the period, clamped 120 s – 2 h; 120 s grace for
  missed one-shots.
- **At-most-once per occurrence** — `tick()` advances `next_run_at` **before**
  dispatch and stamps `pending_slot` in the same save; a scan finding the
  stamp with a dead owner restores the instant **once**; the executions
  ledger's `scheduled_instant` blocks a second fire.
- **Per-home tick lock** `<home>/cron/.tick.lock`.
- **Headless ticks refuse, never spawn** — `hermes cron tick` calls
  `tick(headless=True)`.
- **One ticker, N profiles, sequentially** — never N threads.
- **Cron sessions pass `skip_memory=True`** — memory providers do not run
  during cron.

---

## 12. The messaging gateway

`gateway/run.py` (4,507) plus ~120 siblings.
`gateway/platforms/base.py` (4,359) defines `BasePlatformAdapter`.

**Required interface:** `__init__(config)`, `connect() -> bool`,
`disconnect()`, `send(chat_id, text, …) -> SendResult`, `send_typing(chat_id)`,
`send_image(chat_id, image_url, caption)`, `get_chat_info(chat_id)`.

**Optional:** `send_document`, `send_voice`, `send_video`, `send_animation`,
`send_image_file`.

**Interactive UX hooks:** `send_clarify`, `_send_exec_approval_prompt`,
`send_slash_confirm`, `send_model_picker`, `send_choice_picker`. Button
callback id convention: `cl:<id>:<idx>`, `appr:<id>:<choice>`,
`sc:<choice>:<id>` — shared across adapters.

**Required module function:** `check_<platform>_requirements() -> bool`.

Platform adapters are **plugins** (`plugins/platforms/<name>/adapter.py` +
`plugin.yaml`, registered via `ctx.register_platform()`), so adding a platform
needs no core change. 28 platforms are in the tree (Telegram 6,800 lines,
Discord 6,867, Slack 6,393, Feishu 3,996, Matrix 2,975, …) plus
`api_server` (OpenAI-compatible) and `webhook`.

**Home Assistant is not in the tree** — it moved to the catalog in Oct 2026.

**Two message guards while an agent is running:** the base adapter queues in
`_pending_messages` when the session is active, and the runner intercepts
`/stop`, `/new`, `/queue`, `/status`, `/approve`, `/deny` before interrupting.

**Profile scope:** `gateway/session_identity.py::resolve_identity` answers
"which bot received it / who may admit it / where does it run" once per event
and pins a frozen `RoutingIdentity`. There are two adapter resolvers —
`_intake_adapter_for` (the bot that *received*) and `_delivery_adapter_for`
(the bot that *answers*). Never `self.adapters[platform]`.

**Scoped secrets:** `gateway/platforms/_shared.py::get_scoped_secret` is the
one implementation; a scoped miss returns the **default**, never
`os.environ`.

---

## 13. The plugin system

`hermes_cli/plugins.py` (1,982) is the `PluginManager`; ~40 more files.

| Kind | Location | Discovery |
|---|---|---|
| General | `plugins/<name>/`, `~/.hermes/plugins/`, `./.hermes/plugins/`, pip entry points | later-wins |
| Memory provider | `plugins/memory/<name>/` | bundled → home → project → entry points; **bundled-first** |
| Model provider | `plugins/model-providers/<name>/` | **lazy**, on first lookup; last-writer-wins |
| Platform adapter | `plugins/platforms/<name>/adapter.py` | gateway |
| Context engine / image-gen / video-gen / TTS / web / transcription | `plugins/<kind>/` | ABC + orchestrator |
| Browser | `plugins/browser/{browserbase,browser_use,firecrawl}` | — |
| Computer use | `plugins/computer_use/cua` | — |
| Dashboard auth | `plugins/dashboard_auth/{basic,drain,nous,self_hosted}` | — |

**Hooks a general plugin may register:** `pre_tool_call`, `post_tool_call`,
`pre_llm_call`, `post_llm_call`, `on_session_start`, `on_session_end`. It may
also register tools, CLI subcommands (wired into the argparse tree at startup,
no `main.py` change) and locale directories.

**Plugin host boundary** (`plugins.isolation: host`): `in_process` (default)
imports user plugins; `host` runs every non-bundled plugin in a **per-profile
host process** (`plugin_host.py` parent, `plugin_host_child.py` child,
`plugin_host_wire.py` framed JSON protocol). The child hands plugins a
`RemotePluginContext`; Hermes registers proxies (tools, hooks, commands,
provider objects as subclasses of the ABC it checks).
`plugin_isolation.HOST_UNSUPPORTED_CTX_METHODS` is the one table that cannot
cross. A host never spawns a host.

**Native compat contract:** a *behaviour* contract, not a monolithic
`PLUGIN_API_VERSION`. Hook payloads grow as keyword fields; callbacks are
signature-inspected so old narrow signatures receive only the fields they
declare. Never remove or rename a `PluginContext` method. Unknown manifest
fields are ignored. Deprecations get a once-per-process warning, a documented
replacement, and at least two subsequent minor releases.

**The catalog** (`plugin-catalog/`, 706 files) is the only discovery system for
out-of-tree plugins. One YAML per entry with a **mandatory 40-hex SHA pin**,
human-merged by PR. `removed.yaml` is the kill list (repo URLs compared by
canonical `host/owner/repo`). Provenance lives on the installer-owned
`.install-metadata.json`, **never in the tree**.

**Porting consequence:** the catalog's *entries* are content. The
loader + validator + SHA pin + host boundary are the product.

---

## 14. Providers

`providers/base.py:357` defines `ProviderProfile` — a declarative dataclass:
`name, api_mode, aliases, display_name, description, signup_url, hidden,
env_vars, base_url, models_url, auth_type` (`api_key | oauth_device_code |
oauth_external | copilot | aws_sdk`), `supports_health_check`,
`supports_model_listing`, `auth_handler`, `refresh_credential`,
`classify_api_error`, `supports_vision`, `supports_vision_tool_messages`.

`providers/__init__.py` (610) provides `register_provider()`,
`get_provider_profile()`, `list_providers()`.

**26 bundled provider plugins:** deepseek, fireworks, gemini, gmi,
huggingface, kilocode, kimi-coding, lmstudio, meta-ai, minimax,
nebius-token-factory, nous, novita, nvidia, ollama-cloud, openai-codex,
opencode-zen, openrouter, qwen-oauth, router, solstice, stepfun,
tencent-tokenhub, upstage, vertex, xai, xiaomi, zai.

**In-tree adapters:** `agent/anthropic_adapter.py` (761),
`agent/codex_responses_adapter.py` (1,144), `agent/bedrock_adapter.py`
(1,286), `agent/gemini_native_adapter.py` (856), `agent/vertex_adapter.py`,
`agent/azure_identity_adapter.py`.

**Credential pool** (`agent/credential_pool.py`, 2,776): multi-key with
priority, per-model cooldowns, refresh, and persistence.

**Auxiliary (side-LLM) routing** (`agent/auxiliary_client.py`, 7,413): an
auto chain for text — main provider+model → OpenRouter → Nous Portal →
custom endpoint → native Anthropic → direct API-key providers → None. HTTP
402 falls through the chain. Each task can pin provider/model in config.
`auxiliary_hooks` are observer-only and fail-open, and the main loop's
`pre/post_api_request` events must **not** fire for auxiliary calls.

---

## 15. Context, compaction, tokens

`agent/context_compressor.py` (5,117) plus 7 mixin siblings;
`agent/conversation_compression.py` (4,033) plus 15 siblings.

**Mechanism:** prune old tool results first (**no LLM call**) → pick boundaries
→ generate a structured summary with the `auxiliary` compression model. Head
and tail are protected. Iterative summaries, token-budget tail, scaled
budgets.

**Two layers:** gateway session hygiene at 85% of the context window; agent
`ContextCompressor` at 50% (configurable, per-model overrides), with a
failure cooldown after a provider-proven overflow.

**Stall handling:** a stalled summary stream retries once on
`auxiliary.compression.fallback_chain`; a repeated stall ends with the
deterministic fallback summary through the same pipeline. The pinned route is
a `ContextVar` so the detached stalled worker does not see it.

**Token estimation:** `agent/model_metadata.py` (2,277) —
`CHARS_PER_TOKEN`, `MINIMUM_CONTEXT_LENGTH`, `get_model_context_length`,
`estimate_messages_tokens_rough`, `strip_opaque_replay_items`.

**Usage and cost:** `agent/usage_pricing.py` (681) — `CanonicalUsage`,
`estimate_usage_cost`, `format_cost_label`. Plus `agent/account_usage.py`,
`billing_usage.py`, `credits_tracker.py`, `rate_limit_tracker.py`.

**`/insights`** (`agent/insights.py`, 556):
`InsightsEngine(db).generate(days=30)` → `format_terminal(report)`.

---

## 16. Context files and personalities

`agent/prompt_builder.py` (1,565):

- Loaded from the **CWD only, at startup** — never an install-tree
  `AGENTS.md`.
- Files: `AGENTS.md`, `SOUL.md`, `.cursorrules`, `CLAUDE.md`.
- Capped by `CONTEXT_FILE_MAX_CHARS`, a dynamic cap from the context window,
  and `context_file_max_chars`.
- Read with a 5 s timeout on a daemon thread (a network-backed filesystem can
  fault in an evicted file and block a cold read).
- **Injection scan** (`_scan_context_content`): context scope only — strict
  SSH-backdoor / persistence / exfil patterns are too aggressive for a cloned
  repo's docs. **Matches are blocked.** A user-authored `SOUL.md` in the
  user's own home is the same trust class as `config.yaml` → a hit is
  **warned** and the file still loads.
- **Subdirectory `AGENTS.md` hints** append to the **tool result** (head+tail
  truncated past 32,000 chars), never the system prompt. Paths outside the
  working dir are rejected.

**Personalities** (`hermes_cli/personality.py`): 14 built-ins — helpful,
concise, technical, creative, teacher, kawaii, catgirl, pirate, shakespeare,
surfer, noir, uwu, philosopher, hype. `render_personality_prompt` accepts a
string or a structured dict.

**i18n** (`agent/i18n.py`): `t(key)` resolves plugin packs (last registered
wins) → user overlay → bundled → English → bare key.

---

## 17. The eval harnesses

`evals/` is **not** a unit-test framework. It is ~250 live experiment
scripts, and it is where the real behavioural contracts live.

| Directory | What it encodes |
|---|---|
| `evals/compaction/` | The compaction quality harness: take a real transcript → generate factual recall questions about the region compaction will summarize away → compress under each policy → ask a fresh LLM with **only** the post-compaction context → judge against gold → emit recall accuracy vs tokens retained. Default arm `current+recovery` is the production path; a bare `current` scores 30+ points lower. |
| `evals/postmortem/` | Forensics over a *copy* of `state.db` + rotated logs + git: cost buckets, per-call cache behaviour, delegation timeouts/orphans/batch-join, tool friction, goal-loop behaviour. **Everything is labelled OBSERVED or MODELED — the two are never mixed.** |
| `evals/readtool/` | Read-tool fidelity. |
| `evals/session_search_schema/` | Validates the FTS5 search schema. |
| `evals/tool_search/` | Tool-search live tests. |
| `evals/token_accounting/` | Token accounting, display provenance, replay gates, image cost calibration. |
| `evals/reasoning_replay/` | Reasoning-shape replay. |
| `evals/browser_use/` | Browser benchmark with easy/hard task sets. |
| `evals/core_tool_deferral/` | Core-tool deferral experiment. |
| `evals/codebase_navigability/` | Codebase navigability benchmark. |
| `evals/provider_wire/`, `evals/provider_fallback/` | Provider wire and fallback probes. |

**Porting consequence:** `evals/compaction/` and `evals/postmortem/forensics/`
come first. They encode contracts the README only gestures at.

---

## 18. Batch trajectories

`batch_runner.py`: runs the agent over a JSONL prompt dataset in parallel via
`multiprocessing.Pool`, with per-batch output and checkpointing for
`--resume`. Trajectories are in from/value format. `ALL_POSSIBLE_TOOLS` is
auto-derived from the tool registry so it stays in sync, which gives every
trajectory a consistent `tool_stats` schema and filters hallucinated tool
names when combining datasets.

`trajectory_compressor.py`: protect the head (system, human, first assistant,
first tool) and the last N turns; from the middle, summarize only as many
turns as needed — **never splitting a tool_call/tool_response pair** — and
replace them with one human summary turn.

---

## 19. Other subsystems worth noting

| Subsystem | Source | Note |
|---|---|---|
| `/goal` persistent goal loop | `hermes_cli/goals.py` (1,539) | A goal stays active across turns; after each turn an auxiliary-model judge decides whether it is satisfied. The continuation prompt is a normal user message. **Judge failures are fail-OPEN**; the turn budget is the backstop. `goals.max_turns` 20. Deterministic quality gates (shell commands) must pass before the judge may declare DONE. |
| `/loop` | `hermes_cli/loops.py` | Re-runs a prompt on a cadence — fixed interval, or self-paced with exponential backoff. |
| Checkpoints | `tools/checkpoint_manager.py` (1,455) | **Not a tool** — the LLM never sees it. Automatic snapshots before file-mutating ops, once per conversation turn. A shared bare git store at `~/.hermes/checkpoints/store/` using `GIT_DIR` + `GIT_WORK_TREE` + `GIT_INDEX_FILE` so no git state leaks into the user's project. |
| Worktrees | `hermes_cli/worktree_ops.py` (1,073) | Per-session isolated working dirs; `delegation.worktree_isolation`. |
| LSP integration | `agent/lsp/` (12 files) | Language-server clients, deferred diagnostics, edit checks. |
| Verification recipes | `agent/verify/`, `agent/verification_evidence.py` | Shell-command recipes that must pass before DONE. |
| Code execution kernel | `tools/code_execution_tool.py` (859) | `execute_code` runs Python that calls tools programmatically, reducing LLM round trips. Kernels are LRU-capped and per-child keyed. |
| Approval flow | `tools/approval*.py` (9 files) | `_YOLO_MODE_FROZEN` is read at import (env read frozen so a skill cannot set it mid-process — prompt-injection escalation path). `approvals.mode` is `smart` (guardian LLM) or `off`; `approvals.timeout` 300 s; `cron_mode`/`single_query_mode`/`unattended_mode` are all `deny`. `approvals.deny` fnmatch globs block **even under `--yolo`**. `denial_breaker_threshold` (3) escalates consecutive guardian denials to a hard stop. |
| DM pairing | `gateway/pairing.py` (552) | Code-based approval of new users: 8-char codes from a 32-char unambiguous alphabet via `secrets`, 1-hour expiry, max 3 pending per platform, 1 request per user per 10 min, lockout after 5 failures, `chmod 0600` data files, **codes never logged**. |
| OSV preflight | `tools/osv_check.py` (228) | Malware preflight before an MCP stdio spawn; 12 s wall-clock bound; fail-open on timeout. |
| Secret scoping | `agent/secret_scope.py` (375) | `get_secret` fails closed with `UnscopedSecretError` once `set_multiplex_active(True)`. A multi-home host that forgets to set it has **every guard silently off**. |
| Observability | `agent/monitoring/` | OTLP export over OTLP/HTTP; the OTel SDK is an optional extra imported lazily; fail-isolated on the emitter thread. |
| Local runtime | `hermes_cli/local_runtime/` (17 files) | Ollama / llama.cpp / MLX-style local model management: hardware detection, GGUF handling, context policy, estimator. |
| `hermes_platform` | `hermes_platform/` (13 files) | The ONE answer for OS family, native architecture (`IsWow64Process2` → `platform.machine()`, never `PROCESSOR_ARCHITECTURE` alone), CPU identity, WSL/container/Termux. Facts are cached per process and take **no environment-variable input**. |

---

## 20. What is claimed but not in the tree

| Claim | Reality |
|---|---|
| "Honcho dialectic user modeling" | Catalog plugin only. `plugins/AGENTS.md`: "No new in-tree memory providers (May 2026)". |
| "Home Assistant" platform | Catalog plugin only, moved out of core in Oct 2026. |
| "FTS5 session search **with summarization**" | The `session_search` tool makes **no LLM calls**. The summarization is the compaction summary. |
| "40+ tools" | True — 55 core alone, ~115+ registered names. |
| "Seven terminal backends" | Eight in tree (local, Docker, SSH, Singularity, Modal, managed Modal, Daytona, Vercel Sandbox). |
| "Runs anywhere" | True, but the sandbox backends are the differentiator, not the agent. |

---

## 21. Porting notes for Phoenix (Rust)

1. **The facade + siblings pattern is a file-size ratchet.** Rust modules
   produce the same shape for free.
2. **The prompt-cache invariant is the hardest constraint.** Model the system
   prompt as an immutable `Arc<str>` built once per session; every
   mid-conversation injection must ride a user or tool message.
3. **The SQLite schema is directly portable.** FTS5 needs a bundled SQLite
   (Phoenix already uses `rusqlite` bundled). The CJK tokenizer needs a Rust
   port, or fall back to trigram + `LIKE`.
4. **`ContextVar` profile scoping does not port.** It exists because one
   process serves many profiles. In Rust, an explicit `ProfileScope` struct
   threaded through call sites is cleaner — and probably what you want.
5. **The provider ABC maps directly** to a Rust trait plus
   `HashMap<Scope, HashMap<String, Arc<dyn Provider>>>`.
6. **The global + per-scope registry split** is a good pattern to copy
   verbatim for web-search / TTS / STT / image-gen / context-engine
   registries.
7. **The Tool Search bridge is the key idea** for keeping a Rust tool schema
   small.
8. **The tool-call hook chain** (pre → middleware → execute →
   transform_result → post) should be a trait-object chain.
9. **The `agent/turn_*.py` phase decomposition** is a good map for Rust: one
   trait per phase, with an explicit state machine.
10. **The plugin system does not port as dynamic import.** Use either
    compile-time feature flags, a WASM ABI, or a **process-level JSON-RPC
    plugin host** — the last one ports directly, because Hermes already
    implements it.
11. **The plugin catalog is a distribution channel, not a feature.** Port the
    loader and validator, not the entries.
12. **The evals suite is where the real spec lives** for compaction quality,
    prompt-cache behaviour and delegation. Port `evals/compaction/` and
    `evals/postmortem/forensics/` first.
