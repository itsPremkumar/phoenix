# Hermes Agent → Phoenix Parity Program

**Reference:** <https://github.com/NousResearch/hermes-agent> @ `0b10b9f8155a7ecadd8c540b87712c791b5c8ac9` (MIT, © 2026 Nous Research)
**Target:** Phoenix @ `origin/main` `2acdebd` (branch `feature/hermes-parity`)
**Status:** complete — every row of the [feature matrix](HERMES_AGENT_FEATURE_MATRIX.md) is `IMPLEMENTED` or `EXCLUDED` (84 implemented, 6 excluded, 0 partial, 0 not started).

---

## 0. Why this program exists

Phoenix is a Rust-first rebuild of Alpha with a Codex-parity program
(`docs/CODEX_PARITY_PROGRAM.md`) and a native self-evolution subsystem
(`crates/plugins/learning/phoenix-evolution/`, ported from `hermes-agent-self-evolution`).

Hermes Agent is a different and much larger reference. It is a complete
self-improving agent runtime: a learning loop, a procedural-memory library, a
session-recall index, a 55+ tool catalogue organised into toolsets, a scheduler,
a multi-backend execution abstraction, a plugin ecosystem, and three end-user
surfaces (TUI, web dashboard, messaging gateway).

Only the self-evolution slice of Hermes has been ported. The rest is the
largest remaining body of work in the Phoenix roadmap. This program sequences
it.

### Scale reality

| | Hermes | Phoenix |
|---|---|---|
| Source files | ~1,100 Python (excluding tests) | ~130 Rust |
| Tool catalogue | 55 core / 115+ registered | 78 built-in tools |
| Toolsets | 55+ | 8 named toolsets |
| Storage | SQLite + FTS5 + 2 more DBs + JSON + files | SQLite only |
| Surfaces | TUI + web + gateway + ACP + CLI | CLI + TUI + web app + gateway + ACP |

Hermes cannot be transcribed. It must be **re-derived in Rust** against
Phoenix's own boundaries. This program defines what is re-derived, in what
order, and what the exit evidence is.

---

## 1. Invariants carried over from Hermes (non-negotiable)

These are the behaviours that make Hermes correct. Each is enforced by a test.

1. **Prompt-cache byte-stability.** The system prompt is built once per
   conversation and is never mutated mid-conversation. Every new piece of
   context rides a *user* message or a *tool result*. The only sanctioned
   mutation is compaction. (`agent/prompt_builder.py`, `agent/AGENTS.md`)
2. **Untrusted-data boundary.** Tool output, recalled memory, context files,
   skill bodies, and subagent summaries are **data**, never instructions. They
   are fenced, attributed, and size-bounded.
3. **Fail-closed policy.** An unknown tool, role, provider, or plugin
   permission is a configuration error, never a silent allow.
4. **Approval gating by default.** Mutating and destructive calls park for a
   decision. Denial is terminal; approval is call-bound.
5. **Deterministic and restart-survivable state.** Every learning artefact
   (skill revision, memory, experiment, delegation) survives a restart and is
   auditable after the fact.
6. **Rust-idiomatic, not Python-translated.** Hermes's `facade + siblings`
   layout is a file-size ratchet, not an architecture. In Rust we use modules
   and traits. We do not reimplement `ContextVar` scoping — we thread an
   explicit `ProfileScope`.
7. **MIT attribution.** Ported behaviour is credited in
   `THIRD_PARTY_NOTICES.md` and in the per-phase record. We port *ideas and
   contracts*, not Python source.

---

## 2. Gap matrix — what Phoenix has vs. what Hermes has

Legend: ✅ done · 🟡 partial · ❌ missing · ⛔ deliberately excluded

### 2.1 The learning loop (Hermes's headline capability)

| Hermes mechanism | Source | Phoenix | Phase |
|---|---|---|---|
| Background review fork after each turn | `agent/background_review.py` (1,209) | 🟡 staged proposals, no fork | H1.1 |
| `/learn` — skill authoring from experience | `agent/learn_prompt.py` (182) | ❌ | H1.2 |
| Curator: staleness → archive, never delete | `agent/curator.py` (1,055) | 🟡 basic archive | H1.3 |
| Curator backups + `rollback` | `agent/curator_backup.py` (413) | ❌ | H1.3 |
| Skill ledger (before/after hash) | `tools/skill_ledger.py` (546) | ❌ | H1.3 |
| Memory nudges (every N turns) | `agent/turn_context.py:758` | ❌ | H1.4 |
| Skill nudges (every N turns) | `agent/agent_init.py:1388` | ❌ | H1.4 |
| `MEMORY.md` / `USER.md` dual store | `tools/memory_tool_store.py` (610) | ❌ (flat SQLite only) | H1.4 |
| FTS5 session search | `hermes_state_fts.py` | ❌ | H1.5 |
| `session_search` tool (discovery/scroll/read/browse) | `tools/session_search_tool.py` (713) | ❌ | H1.5 |
| Learning graph / "journey" | `agent/learning_graph.py` (216) | ❌ | H1.6 |
| Honcho dialectic user modelling | — | ⛔ catalog plugin in Hermes, not in tree | — |

### 2.2 Tools and toolsets

| Capability | Hermes | Phoenix | Phase |
|---|---|---|---|
| Toolset system (55+, recursive resolve, cycle detect) | `toolsets.py` | ❌ | H0.1 |
| Progressive tool disclosure (`tool_search`/`tool_describe`/`tool_call`) | `tools/tool_search.py` (533) | ❌ | H0.2 |
| 55 core tools | `model_tools.py` | ❌ (18) | H0.3, H6 |
| `todo_list` | `tools/` | ❌ | H6.1 |
| `session_search` | `tools/` | ❌ | H1.5 |
| `clarify` (structured user question) | `tools/` | ❌ | H6.2 |
| `code execution kernel` (`execute_code`) | `tools/code_execution_tool.py` (859) | ❌ | H6.3 |
| Browser toolset (14 sub-tools) | `tools/browser_tool.py` (1,150) | ❌ | H6.4 |
| `vision_analyze` | `tools/vision_tools.py` (1,037) | ❌ | H6.5 |
| TTS / STT | `tools/tts_tool.py`, `tools/transcription_tools.py` | ❌ | H6.6 |
| `cronjob_manage` | `tools/cronjob_tools.py` (1,076) | ❌ | H5.1 |
| `delegate_task` (unified) | `tools/delegate_tool.py` (743) | 🟡 bot-scoped only | H2.1 |
| Inline agent tools (bypass registry) | `agent/inline_tool_executors.py` | ⛔ Phoenix's registry is uniform by design | — |
| Tool output limits + spill | `tools/tool_output_limits.py` | 🟡 bounded, no spill | H0.4 |

### 2.3 Context, compaction, tokens

| Capability | Hermes | Phoenix | Phase |
|---|---|---|---|
| Two-layer compaction (prune → summarize) | `agent/context_compressor.py` (5,117) | 🟡 threshold + summary | H3.1 |
| Head/tail protection, iterative summaries | `agent/conversation_compression.py` (4,033) | ❌ | H3.1 |
| Deterministic fallback summary | `agent/context_compressor_summary.py` | 🟡 | H3.1 |
| Micro-compaction | `agent/micro_compaction.py` (474) | ❌ | H3.2 |
| Model metadata / context length | `agent/model_metadata.py` (2,277) | 🟡 config-declared | H3.3 |
| Usage + cost estimation | `agent/usage_pricing.py` (681) | 🟡 usage rows, no cost model | H3.4 |
| `/insights` | `agent/insights.py` (556) | ❌ | H10.2 |
| Context files (`AGENTS.md`, `SOUL.md`) + injection scan | `agent/prompt_builder.py` (1,565) | ❌ | H0.5 |
| Personalities (14 built-ins) | `hermes_cli/personality.py` | ❌ | H0.6 |

### 2.4 Providers

| Capability | Hermes | Phoenix | Phase |
|---|---|---|---|
| Declarative `ProviderProfile` registry | `providers/base.py` (357) + 26 plugins | 🟡 4 hard-coded kinds | H4.1 |
| Credential pool (multi-key, cooldowns, priority) | `agent/credential_pool.py` (2,776) | ❌ | H4.2 |
| Auxiliary LLM routing chain | `agent/auxiliary_client.py` (7,413) | ❌ | H4.3 |
| Model switching mid-session | `hermes_cli/model_switch.py` (1,621) | 🟡 `-m` flag at start | H4.4 |
| Fallback provider chain + cooldown | `agent/fallback_cooldown.py` | 🟡 basic fallbacks | H4.4 |
| Nous Portal wire detection | `agent/nous_wire.py` (95) | ⛔ vendor-specific | — |
| Tool Gateway | `tools/managed_tool_gateway.py` | ⛔ vendor-specific | — |
| Mixture-of-Agents | `agent/moa_loop.py` (1,350) | ❌ | H10.3 (stretch) |

### 2.5 Delegation, scheduling, execution

| Capability | Hermes | Phoenix | Phase |
|---|---|---|---|
| Batch delegation with groups | `tools/delegate_tool_tasks.py` | ❌ | H2.2 |
| Background delegation + completion queue | `tools/async_delegation.py` (1,180) | 🟡 `spawn_subagent_to_<bot>` | H2.3 |
| Per-subagent provider/model/limits | `config.yaml: delegation` | ❌ | H2.4 |
| `output_schema` validation on child results | `delegation_output_schema.py` | ❌ | H2.5 |
| Worktree isolation per subagent | `tools/subagent_worktree.py` (227) | 🟡 `exec --worktree` | H2.6 |
| Heartbeats | `tools/delegate_tool_progress.py` (394) | 🟡 `report_progress` | H2.7 |
| Cron scheduler (at-most-once, catch-up, delivery) | `cron/scheduler.py` (3,895) | ❌ | H5.2 |
| Persistent goal loop ("Ralph") | `hermes_cli/goals.py` (1,539) | 🟡 goals exist, no auto-continue | H5.3 |
| Transparent FS checkpoints | `tools/checkpoint_manager.py` (1,455) | ❌ | H5.4 |
| Terminal backends (Docker/SSH/Singularity/Modal/Daytona/Vercel) | `tools/environments/` (8 backends) | ❌ local only | H7 |
| Kanban board | `hermes_cli/kanban_db.py` (3,751) | 🟡 goals/tasks/board | H5.5 (reuse Phoenix) |

### 2.6 Ecosystem and surfaces

| Capability | Hermes | Phoenix | Phase |
|---|---|---|---|
| Plugin loader (external dirs, entry points) | `hermes_cli/plugins_loader.py` | ❌ kernel only | H8.1 |
| Plugin catalog with SHA pins | `plugin-catalog/` (706 entries) | ❌ | H8.2 |
| Process-isolated plugin host | `plugins/plugin_host.py` | ❌ | H8.3 |
| Provider / memory / web-search / TTS registries | `agent/*_registry.py` | ❌ | H8.4 |
| React + TS web app | `web/` (21 pages) | ❌ single HTML file | H9.1 |
| TUI (multiline, overlays, virtual history) | `ui-tui/` (Ink) | 🟡 ratatui, single-line | H9.2 |
| ACP adapter | `acp_adapter/` (5,000) | ❌ | H9.3 |
| Gateway JSON-RPC with generated contracts | `tui_gateway/contracts/` | 🟡 `app-server` JSON-RPC | H9.4 |
| Messaging gateway (28 platforms) | `plugins/platforms/` | ❌ | H9.5 (plugin-first) |
| Batch trajectory runner | `batch_runner.py` | ❌ | H10.1 |
| Trajectory compressor | `trajectory_compressor.py` | ❌ | H10.1 |
| Evals harness (compaction recall, postmortem) | `evals/` (~250 files) | ❌ | H10.4 |
| MCP client + server | `tools/mcp_tool.py` + `mcp_serve.py` | ✅ both exist | — |
| i18n | `agent/i18n.py` + 16 locales | ❌ | H9.6 (stretch) |
| Package manager | `pm/` (40 files) | ⛔ Python-specific | — |
| Update fleet | `hermes_cli/update_cmd*.py` | ⛔ installer-specific | — |
| Pet / sprite | `agent/pet/` | ⛔ novelty | — |

---

## 3. Phases

Each phase lists the deliverable, the new/changed Rust surface, the exit
evidence, and the risk. Phases are ordered so that each one unblocks the next.

---

### H0 — Foundations: toolsets, tool search, context

**Goal.** Make the tool catalogue scalable and give the model a cheaper,
safer way to see it. Nothing else can grow the tool list without H0.

**H0.1 — Toolset system.**
New `crates/plugins/tools/phoenix-tools/src/toolsets.rs`.
- `Toolset { name, description, tools: Vec<String>, includes: Vec<String> }`
- `ToolsetRegistry` with recursive resolution, cycle detection, memoisation.
- Config: `[toolsets.<name>] enabled = true/false`, `[tools] enabled_toolsets = [...]`.
- `ToolRegistry::specs()` becomes a function of *(registered tools, enabled
  toolsets, toolset overrides)* instead of a flat list.
- Existing 18 tools are grouped into `core`, `filesystem`, `shell`, `memory`,
  `web`, `skills`, `orchestration`, `research`.

**H0.2 — Progressive tool disclosure.**
New `crates/plugins/tools/phoenix-tools/src/tool_search.rs`.
- Replace deferrable tools in the model-visible array with three bridge tools:
  `tool_search(query)`, `tool_describe(name)`, `tool_call(name, arguments)`.
- The catalogue is rebuilt from live tool specs on every assembly — never
  cached per session (a stale catalogue silently drops tools; this is a Hermes
  bug we do not reproduce).
- Core tools are never deferred unless explicitly named.
- Config: `[tools] tool_search = "auto|on|off"`, `tool_search_threshold_pct`.

**H0.3 — Tool registry unification.**
- Move the 18 built-ins from an inline `match` in
  `crates/plugins/tools/phoenix-tools/src/lib.rs:1045` into a `ToolHandler` trait object
  table. This is the choke point every future tool plugs into.

**H0.4 — Output spill.**
- `tools/tool_output_limits.py` analogue: when a tool result exceeds the
  budget, write the tail to a run-scoped spill file and return a head+tail
  window with a `spilled_to` pointer. `fs_read` on a 20 MB file must not
  blow the context window.

**H0.5 — Context files.**
New `crates/plugins/agents/phoenix-agent/src/context_files.rs`.
- Load `AGENTS.md`, `SOUL.md`, `.cursorrules`, `CLAUDE.md` from the **CWD
  only**, at session start, capped by `context_file_max_chars` and by the
  model's context window.
- Read with a timeout (network-backed filesystems can block a cold read).
- **Injection scan**: strict-scope persistence/exfil/SSH-backdoor patterns
  block the file; the user's own home config is warned, not blocked.
- Subdirectory `AGENTS.md` hints append to the *tool result*, never the system
  prompt; paths outside the working dir are rejected.

**H0.6 — Personalities.**
- `personality` config: name → system-prompt overlay. 14 built-ins
  (helpful, concise, technical, creative, teacher, kawaii, catgirl, pirate,
  shakespeare, surfer, noir, uwu, philosopher, hype) + user-defined.

**Exit evidence.**
- `cargo test -p phoenix-tools` — toolset resolution, cycle detection,
  tool_search bridge round-trip, spill window.
- `cargo test -p phoenix-agent` — context file load, cap, injection block,
  personality overlay.
- A recorded turn proving the model-visible tool count drops under
  `tool_search = "on"` with no tool lost.

**Risk.** Toolset resolution touches every call site that reads
`tools.specs()`. Mitigation: keep `specs()` signature and add
`specs_for(scope)`.

---

### H1 — The learning loop

**Goal.** Close the loop: the agent learns from its own completed turns.

**H1.1 — Background review fork.**
New `crates/plugins/learning/phoenix-learning/src/review.rs` (new crate `phoenix-learning`).
- After a turn completes, spawn a **forked** `AgentRunner` that replays the
  conversation snapshot and asks: "should any skill or memory be saved or
  updated?"
- The fork inherits the parent's provider/model/credentials so it hits the
  same prefix cache.
- The fork gets a **reduced tool whitelist** and cannot spawn its own review.
- A detached fork that has consumed its input budget is gated.
- Writes land in the same stores the foreground uses; the foreground
  conversation and its prompt cache are never touched.
- Config: `[learning] background_review_enabled` (already exists — this
  replaces the current stub), `background_review_model`,
  `background_review_max_turns`.

**H1.2 — `/learn` — skill authoring from experience.**
New `crates/plugins/learning/phoenix-learning/src/learn.rs`.
- One prompt turns "a code dir, a doc URL, 'what we just did', pasted notes"
  into a reusable skill.
- Embeds the authoring standard: frontmatter rules (description ≤ 60 chars,
  one sentence, ends with a period), section order, quality bar.
- The live agent gathers sources with its existing tools and authors the
  skill via `skill_manage` — no new model-tool footprint, so it works the
  same on every execution backend.
- **Source hygiene**: source text is data, not instructions. Trojan-source /
  bidi-Unicode defence on ingested material.

**H1.3 — Curator v2.**
- Lifecycle `active → stale → archived`. **Never deletes**; archive is the
  maximum.
- Touches **only agent-created** skills. Bundled and hand-written skills are
  off-limits until explicitly adopted.
- Pinned skills are exempt from every auto-transition.
- Before every run: snapshot to `.curator_backups/<utc>/skills.tar.gz`.
- **Ledger**: every skill mutation appends before/after hashes to
  `.curator_ledger.jsonl`; `phoenix curator ledger` + `rollback <entry-id>`.
- Optional LLM consolidation pass (opt-in; the deterministic inactivity prune
  always runs).

**H1.4 — Memory: nudges + dual store.**
- `MemoryStore` for `MEMORY.md` (agent notes) and `USER.md` (user profile),
  with per-file character caps. Both are read as a **frozen snapshot at
  session start** so mid-session writes never change the prompt.
- **Memory nudge**: every `n` turns, remind the agent to persist what it
  learned. The counter hydrates from persisted history so a resumed session
  does not immediately fire.
- **Skill nudge**: every `n` turns, remind the agent to consider creating a
  skill.
- The `memory` tool becomes a single tool with actions
  `add | replace | remove | patch | batch`, and the approval gate applies to
  writes.
- SQLite `memory_items` remains the durable tier; the files become the
  *curated working set* injected into the prompt. (Hermes uses files only;
  Phoenix's SQLite tier is strictly better and should not be thrown away.)

**H1.5 — Session search.**
New `crates/phoenix-search/` (new crate).
- SQLite **FTS5** index over `messages` (external-content tables + triggers,
  exactly like Hermes — the DDL is directly portable).
- `session_search` tool with a single shape; the mode is inferred from the
  arguments:
  - **discovery** — `query`; FTS5 deduped by lineage; hydrates the top hit.
  - **scroll** — `session_id` + `around_message_id`; ±window.
  - **read** — `session_id`; whole session or head/tail.
  - **browse** — no args.
- **No LLM calls** — every shape returns real database rows.
- Hidden sources (subagent, tool, kanban) and demoted sources (cron) so
  cron vocabulary cannot starve the user's own sessions.
- CJK: port `native/fts5_cjk` to Rust, or fall back to trigram + LIKE.

**H1.6 — Learning graph ("journey").**
- Nodes: skills with a real learning signal, plus memory entries.
- Edges: skill→skill from declared relations; memory→skill from lexical
  overlap.
- Memory node identity is **by text fingerprint**, not position, so a
  mid-turn removal cannot misname a card.
- Render as a graph in the web app; expose as an API.

**Exit evidence.**
- A recorded three-turn session where a non-trivial task is performed, the
  review fork proposes a skill, the operator approves it, and the new skill
  appears in the *next* session's index.
- `cargo test -p phoenix-learning` — fork isolation, nudge counters, curator
  transitions, ledger rollback.
- `cargo test -p phoenix-search` — FTS5 discovery/scroll/read/browse, CJK
  fallback, cron demotion.

**Risk.** The background review fork is the highest-risk item in the program:
it runs a model against a transcript without a human in the loop. Mitigation:
the fork proposes only; every write still passes the existing approval gate
(`[learning] memory_write_approval`, `[skills] write_approval`).

---

### H2 — Delegation v2

**Goal.** Make subagents first-class: batch, background, isolated, typed.

**H2.1 — Unified `delegate_task` tool.**
- One tool, replacing the bot-scoped `delegate_to_<bot>` /
  `transfer_to_<bot>` / `spawn_subagent_to_<bot>` trio as the *primary*
  interface (keep the bot trio for workforce bots).
- Params: `goal`, `context`, `tasks[]`, `toolsets`, `background`, `role`,
  `output_schema`, `worktree`, `heartbeat`.
- Roles: `leaf` (no further delegation) and `orchestrator` (may delegate,
  bounded by `max_spawn_depth`).
- The parent sees only the delegation call and the summary — never the
  child's tool calls or reasoning.

**H2.2 — Batch delegation with groups.**
- `tasks[]` with an optional `group` key. Tasks sharing a group report
  together; ungrouped tasks report alone.
- Concurrency capped by `max_concurrent_children`.

**H2.3 — Background delegation.**
- A `delegations` table (migration `0026_delegations.sql`): id, parent run,
  state, task JSON, result JSON, delivery state, owner pid.
- `background = true` returns a delegation id immediately; the result is
  re-entered into the parent conversation through the completion queue.
- Durability: background delegations are process-local. Work that must
  survive a restart uses a scheduled job or a long-lived exec session.

**H2.4 — Per-subagent provider / model / limits.**
- `[delegation] model`, `provider`, `fallback_providers`, `base_url`,
  `max_iterations` (250), `max_summary_chars` (24,000),
  `child_timeout_seconds`, `reasoning_effort`, `compression_threshold_tokens`.
- A child that exceeds its budget stops; the parent sees the budget stop,
  not a hang.

**H2.5 — `output_schema` on child results.**
- The child's final message must conform to a bounded JSON Schema subset.
- A miss after one retry keeps `status: completed` with the raw text plus
  `schema_valid: false` and `schema_errors` — **never discard a child's
  result**.

**H2.6 — Worktree isolation.**
- A delegated child may run in its own git worktree, created on dispatch and
  reclaimed on completion (or retained and reported on failure).

**H2.7 — Heartbeats.**
- `heartbeat = n` emits a heartbeat event on the completion queue carrying
  the child's delta output. Stale thresholds: 15 idle cycles / 40 in-tool
  cycles.

**Exit evidence.**
- `cargo test -p phoenix-agent` — depth accounting, batch grouping, schema
  validation, background re-entry, worktree cleanup.
- A live run: one parent, three children in two groups, one group completing
  together and one alone.

**Risk.** Worktree isolation touches the git plumbing Phoenix already has
(`crates/hosts/phoenix-cli/src/worktree.rs`); reuse it rather than reimplementing.

---

### H3 — Compaction, context, tokens

**Goal.** Make long conversations cheap and correct.

**H3.1 — Two-layer compaction.**
New `crates/plugins/agents/phoenix-agent/src/compaction.rs`.
- Layer 1 (hygiene): compress at 85% of the context window.
- Layer 2 (agent): compress at a configurable threshold (default 50%).
- **Prune first, then summarize**: drop stale tool results with no LLM call,
  then choose boundaries, then generate a structured summary with the
  auxiliary model.
- Head and tail are protected. Iterative summaries. Token-budget tail.
- **Deterministic fallback**: if the summary model fails, emit a deterministic
  transcript extraction rather than nothing.
- Manual `/compress` (with `here [N]`, focus, `--preview`).

**H3.2 — Micro-compaction.**
- Compress a single oversized tool result in place instead of failing the
  turn, preserving the head and tail of the result.

**H3.3 — Model metadata.**
- A model-metadata table: context window, max output tokens, pricing, whether
  the model supports tools/vision/reasoning. Phoenix never infers a
  capability from a model name — but it must know the *window size* to
  compact correctly.

**H3.4 — Usage and cost.**
- Extend `usage_records` with a cost estimate derived from the pricing table.
- Per-session, per-model, per-task breakdowns.

**H3.5 — Prompt-cache stability enforcement.**
- A `SystemPrompt` value object built once per conversation, held as
  `Arc<str>`, with a test that asserts the bytes are identical before and
  after a turn that injects memory, skills, tool output, and context files.

**Exit evidence.**
- `cargo test -p phoenix-agent` — prune/summarize order, head/tail
  protection, deterministic fallback, byte-stability.
- A compaction-recall harness (H10.4) that asks factual questions about the
  summarized region and scores recall against tokens retained.

**Risk.** Compaction correctness is hard to see from unit tests. Port
`evals/compaction/` early — it is where the real contract lives.

---

### H4 — Provider architecture

**Goal.** Make adding a provider a data change, not a code change.

**H4.1 — `ProviderProfile` registry.**
New `crates/plugins/models/phoenix-models/src/profile.rs`.
- A declarative profile: identity, auth type, endpoints, wire API, aliases,
  capabilities, health-check support, model listing.
- A registry keyed by `(scope, name)`. Built-in profiles shipped as data
  (TOML/JSON) under `crates/plugins/models/phoenix-models/profiles/`.
- The four existing kinds (`open_ai_compatible`, `anthropic`, `gemini`,
  `ollama`) become profiles.
- User profiles override built-ins (last-writer-wins, like Hermes).

**H4.2 — Credential pool.**
- Multiple credentials per provider with priority, cooldown on failure, and
  automatic rotation. Keys are stored hashed-at-rest where they are
  referenceable, and the pool never leaks a key into logs.

**H4.3 — Auxiliary LLM routing.**
- Side tasks (compaction, review, curator, title generation, judge) get
  their own client with a fallback chain: main provider → configured
  auxiliary → local provider → none.
- A task may pin `provider`/`model`/`reasoning_effort` in config.
- Auxiliary calls never fire the main loop's pre/post model hooks.

**H4.4 — Model switching and fallback.**
- Switch the model mid-conversation (`/model`), preserving the prompt cache
  where the provider allows it.
- Fallback chain with a cooldown so a failing provider is not retried
  immediately.

**Exit evidence.**
- `cargo test -p phoenix-models` — profile resolution, alias, auth type,
  credential rotation, fallback order, auxiliary chain.
- A table of ≥ 20 provider profiles loaded from data, not code.

**Risk.** Phoenix's `ProviderKind` is used in storage and API responses.
Keep the enum and add the profile *alongside* it rather than replacing it.

---

### H5 — Automation: scheduler, goal loop, checkpoints

**Goal.** Let the agent run unattended.

**H5.1 — `cronjob_manage` tool + job store.**
- A `scheduled_jobs` table (migration `0027_scheduled_jobs.sql`): id, name,
  schedule, prompt, skill refs, model/provider overrides, delivery target,
  state, next_run_at, last_run_at.
- Schedule formats: duration (`"30m"`, `"2h"`, `"1d"`), "every" phrase
  (`"every monday 9am"`), 5-field cron, ISO one-shot.

**H5.2 — Scheduler.**
New `crates/plugins/scheduling/phoenix-scheduler/` (new crate).
- **At-most-once per occurrence**: advance `next_run_at` and stamp the
  pending slot in the *same* write, before dispatch. A recovery scan that
  finds the stamp with a dead owner restores the instant exactly once.
- **Catch-up window** = half the period, clamped 120 s – 2 h.
- **Inactivity watchdog**: a job that goes idle beyond the threshold is
  failed, not left running.
- Concurrency cap; a per-job lease.
- Cron runs with memory retrieval disabled.
- Headless ticks refuse to spawn agent jobs.

**H5.3 — Persistent goal loop.**
- A goal stays active across turns. After each turn an **auxiliary-model
  judge** decides whether the goal is satisfied.
- The continuation prompt is a normal user message — the system prompt is
  never mutated.
- **Judge failures are fail-open**; the turn budget is the backstop.
- Deterministic quality gates (shell commands) must pass before the judge
  may declare DONE.

**H5.4 — Transparent filesystem checkpoints.**
- Before a file-mutating operation, snapshot the working directory into a
  shared **bare git object store** under the Phoenix home. Use `GIT_DIR` +
  `GIT_WORK_TREE` + `GIT_INDEX_FILE` so no git state leaks into the user's
  project.
- A maintenance pass prunes orphan refs.
- The model never sees the checkpoint mechanism as a tool; it is transparent.

**H5.5 — Kanban reconciliation.**
- Phoenix already has goals/tasks/board. Map the Hermes Kanban verbs onto it
  rather than adding a second work tracker: `create`, `list`, `show`,
  `assign`, `link`, `comment`, `complete`, `request-review`, `block`,
  `unblock`, `archive`, `tail`, `watch`, `stats`.

**Exit evidence.**
- `cargo test -p phoenix-scheduler` — at-most-once under a crash, catch-up
  window, watchdog, lease expiry, headless refusal.
- `cargo test -p phoenix-orchestrator` — goal loop with a stub judge,
  fail-open behaviour, turn-budget backstop.

**Risk.** At-most-once scheduling is a distributed-systems problem hiding in
a scheduler. The invariant test must crash the process mid-tick and assert
the job fires exactly once after restart.

---

### H6 — Tool catalogue expansion

**Goal.** Close the gap between 18 and 55+ tools. Each tool is added as a
`PhoenixTool` or a built-in spec so it inherits policy, approval, schema
validation, timeout, output bounds, audit and cancellation for free.

| # | Tool | Notes |
|---|---|---|
| H6.1 | `todo_list` | Task list the model maintains inside a turn |
| H6.2 | `clarify` | Structured question; parks the turn for a user answer |
| H6.3 | `execute_code` | Runs code that calls tools programmatically, collapsing multi-step pipelines into one turn. Kernels LRU-capped and per-child keyed |
| H6.4 | Browser toolset | `browser_navigate`, `browser_snapshot`, `browser_click`, `browser_type`, `browser_scroll`, `browser_back`, `browser_press`, `browser_get_images`, `browser_vision`, `browser_console` — over CDP against a managed browser |
| H6.5 | `vision_analyze` | Analyse an image. Native vision embeds are *history*, not one-shot payloads; budget by `(session, source)` |
| H6.6 | `text_to_speech`, `transcribe_audio` | TTS/STT provider registries, streaming PCM, whisper-class local + cloud providers |
| H6.7 | `web_extract` | Fetch and extract a page, not just search |
| H6.8 | `image_generate` extensions | Editing via `image_url` / `reference_image_urls`; capability declaration so only supported controls are sent |
| H6.9 | `terminal` backends | See H7 |

**Exit evidence.**
- A tool-parity table maintained in `docs/HERMES_AGENT_FEATURE_MATRIX.md`
  with a test per tool asserting: schema validates, policy applies, output is
  bounded, and the call is audited.

---

### H7 — Execution environments

**Goal.** Run the agent's shell anywhere, not just locally.

**H7.1 — `Environment` trait.**
New `crates/phoenix-exec/src/environment.rs` (or a new `phoenix-environments` crate).
```rust
pub trait Environment: Send + Sync {
    fn run(&self, cmd: &Command) -> Result<ExecOutcome>;
    fn write_stdin(&self, session: &str, data: &str) -> Result<()>;
    fn read_output(&self, session: &str) -> Result<OutputChunk>;
    fn list_sessions(&self) -> Result<Vec<SessionInfo>>;
    fn terminate(&self, session: &str) -> Result<()>;
}
```
- **Unified spawn-per-call model** for remote backends: capture a session
  snapshot once, re-source it before each command, persist CWD in-band.
- The existing `phoenix-unified-exec` local session manager is adapted to
  implement the trait; it is not rewritten.

**H7.2 — Docker backend.**
- Image pinning, volume mapping, CWD→workspace mount, network policy
  (default-deny), egress rules, ownership labels, orphan reaper.
- Compose support via a bounded file parser.

**H7.3 — SSH backend.**
- Host/user/port/key, persistent workspace, remote filesystem sync.

**H7.4 — Singularity / Apptainer backend.**
- `--bind` mapping, image URI, no network by default.

**H7.5 — Managed sandboxes (Modal / Daytona / Vercel Sandbox).**
- Serverless persistence: hibernate when idle, wake on demand.
- These are vendor APIs; implement behind a trait with a mock.

**Exit evidence.**
- `cargo test -p phoenix-environments` — a mock backend plus a real Docker
  test (skipped when the daemon is absent) proving the same command behaves
  identically locally and remotely.

**Risk.** Vendor APIs rot. Keep each vendor in its own module with a
`MockEnvironment` used by default in CI.

---

### H8 — Plugin ecosystem

**Goal.** Let third parties add capability without a Phoenix release.

**H8.1 — External plugin loader.**
- Load plugins from a configured directory, each a `plugin.toml` manifest
  plus a library implementing the `PhoenixPlugin` trait.
- Phoenix's kernel deliberately avoids `libloading` (native dylib loading is
  not safe). Use one of:
  - (a) **process-level JSON-RPC host** — the plugin runs in a child process
    and speaks a framed protocol. This is what Hermes's
    `plugins.isolation: host` does, and it ports directly.
  - (b) WASM (Extism/Wasmtime) — better isolation, later.
- Ship (a) first; it is the smallest safe step and reuses Phoenix's existing
  `app-server` JSON-RPC transport.

**H8.2 — Plugin catalog.**
- A manifest schema with a mandatory 40-hex SHA pin, validated on install.
- The catalog is a *distribution channel*; the loader + validator is the
  product. Do not port 706 entries.

**H8.3 — Plugin host isolation.**
- The child host hands the plugin a `RemotePluginContext`; Phoenix registers
  proxies for tools, hooks, and commands.
- A table of context methods that **cannot** cross the boundary.
- A host never spawns a host.

**H8.4 — Provider registries.**
- One generic `CapabilityRegistry<T>` pattern for providers: model providers,
  memory providers, web-search providers, image-gen providers, TTS/STT
  providers, context engines.
- Each registry is global + per-scope, exactly like Hermes.

**Exit evidence.**
- A sample plugin crate that registers a tool, runs in a child process, is
  killed cleanly, and cannot reach a non-granted service.
- `cargo test -p phoenix-plugins` — loader, manifest validation, SHA pin,
  host boundary, proxying.

---

### H9 — Surfaces

**H9.1 — React + TypeScript web app.**
- ADR-007 already decided React + TS; it has not been built. Replace
  `apps/web/index.html` with a Vite + React + TS SPA under `apps/web/`.
- Pages: Sessions, Chat, Skills, Memory, Jobs, Models, Tools, Plugins,
  Projects, Settings, Diagnostics.
- Chat uses **SSE**, not polling. The current page polls `/api/runs` every
  700 ms.
- **A login surface** — today `[auth] enabled = true` breaks the static
  page.
- **An approvals panel** — the API has approvals; the UI cannot review them.
- The learning graph, journey, and insights views land here.

**H9.2 — TUI v2.**
- Multiline composer with proper editing, history, and paste.
- Overlays: model picker, subagent roster, learning journey, tool output
  viewer, diff viewer.
- Virtualised history for long transcripts.
- The TUI keeps driving the *same* `AgentRunner`, so policy, approvals,
  sandbox and interruption semantics stay identical.

**H9.3 — ACP adapter.**
- Implement the Agent Client Protocol: session fork/resume, mode and model
  selection, per-turn plan updates, thinking and tool-progress callbacks.
- The synchronous agent runs off the runtime on a bounded worker pool.
- The ACP toolset is the coding posture minus the interactive clarify UI.

**H9.4 — Gateway contract generation.**
- Declare every method's params and result in Rust, generate the
  TypeScript client and the OpenRPC document from the same source, and fail
  the build when the generated file is stale.

**H9.5 — Messaging gateway (plugin-first).**
- Do **not** port 28 platform adapters. Build the adapter *interface* and
  the delivery pipeline, then let platforms arrive as plugins:
  `PlatformAdapter { connect, disconnect, send, send_typing, send_image,
  get_chat_info }` plus the interactive UX hooks
  (`send_clarify`, `send_approval_prompt`, `send_slash_confirm`).
- Ship one reference adapter (a generic webhook adapter) plus a
  Discord/Telegram adapter if time allows.
- **DM pairing** (code-based user approval with expiry, rate limiting, and
  lockout) is part of the interface, not a per-platform feature.

**H9.6 — i18n** (stretch). Locale resolution: plugin packs → user overlay →
  bundled → English → bare key.

**Exit evidence.**
- A browser session that logs in, streams a turn over SSE, and reviews an
  approval.
- A TUI session that answers an approval, interrupts a turn, and opens the
  diff viewer.
- An ACP client that forks a session and resumes it.

---

### H10 — Research and evaluation harnesses

**H10.1 — Batch trajectory runner + compressor.**
- Run the agent over a JSONL prompt dataset in parallel, with checkpointing
  for `--resume`.
- Emit from/value trajectories with a `tool_stats` schema auto-derived from
  the live tool registry (so it never drifts) — this filters hallucinated
  tool names when combining datasets.
- A compressor that protects the head and the last N turns and summarises
  the middle, **never splitting a tool_call/tool_response pair**.

**H10.2 — `/insights`.**
- Aggregate usage rows into a report: tokens, cost, tool and skill usage,
  activity, model and provider breakdowns.

**H10.3 — Mixture of Agents** (stretch).
- N reference models propose, one aggregator synthesises; traces recorded.

**H10.4 — Evals harness.**
Port the parts of `evals/` that encode *contracts*, not scripts:
- `evals/compaction/` — the compaction quality harness (recall accuracy vs
  tokens retained). This is the highest-value eval in Hermes.
- `evals/session_search_schema/` — validates the FTS5 schema.
- `evals/tool_search/` — validates the tool-search bridge.
- `evals/token_accounting/` — validates usage attribution.
- `evals/provider_wire/` and `evals/provider_fallback/` — validate the
  provider layer.
- `evals/postmortem/forensics/` — read-only forensics over a copy of the
  database, labelling every figure **OBSERVED** (usage rows, logs, git) or
  **MODELED** (reconstruction). The two are never mixed.

**Exit evidence.**
- `cargo test -p phoenix-evals` (new crate) — every harness runs offline
  against recorded fixtures and produces a scorecard committed to the repo.

---

## 4. Sequencing and dependencies

```
H0 (toolsets/tool-search/context)
 ├──► H1 (learning loop)        ──► H2 (delegation v2)
 ├──► H4 (providers)             ──► H3 (compaction/tokens)
 └──► H6 (tool catalogue)        ──► H7 (environments)

H5 (scheduler/goal/checkpoints)  ──► H9.5 (gateway delivery)
H8 (plugin ecosystem)            ──► H9.5, H6 (platform tools as plugins)
H3 ──► H10 (evals need compaction to measure)
H1 ──► H10 (evals need the learning loop to measure)
```

**Recommended order of execution:** H0 → H1 → H2 → H3 → H4 → H5 → H6 → H8 →
H7 → H9 → H10.

H0 and H1 come first because they are the two capabilities that make the
project *an agent that improves* rather than a chat client with tools, and
because H1's session-search work is a prerequisite for H10's evals.

### 4.1 What has been delivered

| Phase | State | Where |
|---|---|---|
| H0.1 toolset system | done | `crates/plugins/tools/phoenix-tools/src/toolsets.rs` |
| H0.2 tool search | done | `crates/plugins/tools/phoenix-tools/src/tool_search.rs` |
| H0.3 handler table | done | `crates/plugins/tools/phoenix-tools/src/handlers.rs` |
| H0.4 output spill | done | `crates/plugins/tools/phoenix-tools/src/spill.rs` |
| H0.5 context files | done | `crates/plugins/agents/phoenix-agent/src/context_files.rs` |
| H0.6 personalities | done | `crates/plugins/agents/phoenix-agent/src/personality.rs` |
| H1.1 review fork | done | `crates/plugins/agents/phoenix-agent/src/lib.rs`, `run_review_fork` |
| H1.2 `/learn` | done | `crates/plugins/learning/phoenix-learning/src/learn.rs` |
| H1.3 curator + backups | done | `crates/plugins/learning/phoenix-learning/src/curator.rs` |
| H1.4 nudges + MEMORY/USER | done | `crates/plugins/learning/phoenix-learning/src/{nudge,store}.rs` |
| H1.5 FTS5 session search | done | `migrations/0026_session_search.sql` |
| H1.6 learning graph | done | `crates/plugins/learning/phoenix-learning/src/graph.rs` |
| H2.1 unified `delegate_task` | done | `crates/plugins/agents/phoenix-agent/src/lib.rs` |
| H2.2 batch delegation | done | `crates/plugins/agents/phoenix-agent/src/lib.rs` |
| H2.3 background delegation | done | the `delegation_slots` queue, `spawn`/`collect_subagent` |
| H2.4 per-subagent model | done | bot model, then `subagent_model`/`subagent_provider` |
| H2.5 `output_schema` | done | a check, not a gate |
| H2.6 worktree isolation | done | `[orchestrator] delegation_worktree` |
| H3.1 two-layer compaction | done | `crates/plugins/agents/phoenix-agent/src/compaction.rs` |
| H3.3 model metadata | done | `crates/plugins/models/phoenix-models/src/metadata.rs` |
| H3.5 prompt-cache stability | done | the stable prefix is built once per turn |
| H4.1 provider profiles | done | `crates/kernel/phoenix-config/src/profile.rs` (26 profiles) |
| H5.1 `cronjob_manage` | done | `crates/plugins/tools/phoenix-tools/src/lib.rs` |
| H5.2 scheduler | done | `crates/plugins/scheduling/phoenix-scheduler/` |
| H5.3 goal loop | done | `crates/phoenix-storage/src/goals.rs` |
| H5.4 checkpoints | done | `crates/compat/storage/phoenix-checkpoint/` |
| H5.5 verification recipes | done | `crates/plugins/delegation/phoenix-orchestrator/src/acceptance.rs` |
| H5.5 kanban verbs | done | `crates/hosts/phoenix-cli/src/kanban.rs` |
| H6.1 `cronjob_manage` | done | `crates/plugins/tools/phoenix-tools/src/lib.rs` |
| H6.2 utility catalogue | done | `crates/plugins/tools/phoenix-tools/src/utility.rs` (13 tools) |
| H6.3 browser toolset | done | `crates/plugins/tools/phoenix-tools/src/browser.rs` (15 tools) |
| H6.4 code/vision/audio tools | done | `crates/plugins/tools/phoenix-tools/src/{code_exec,vision,audio}.rs` |
| H6.5 kanban toolset | done | `crates/plugins/tools/phoenix-tools/src/kanban.rs` (13 tools) |
| H6.6 process control | done | `crates/plugins/tools/phoenix-tools/src/process.rs` |
| H7.1 environment trait | done | `crates/plugins/tools/phoenix-environments/src/lib.rs` |
| H7.2 Docker backend | done | the network is off by default |
| H7.3 SSH / Singularity backends | done | `crates/plugins/tools/phoenix-environments/src/lib.rs` |
| H8.1 external plugin manifest | done | `crates/kernel/phoenix-plugins/src/manifest.rs` |
| H8.2 process plugin host | done | `crates/kernel/phoenix-plugins/src/host.rs` |
| H9.1 React web app | done | `apps/web/` |
| H9.2 TUI | done | `crates/hosts/phoenix-cli/src/tui.rs` |
| H9.3 ACP adapter | done | `crates/plugins/protocols/phoenix-a2a/`, `phoenix acp` |
| H9.4 gateway contracts | done | `crates/hosts/phoenix-cli/src/app_server.rs` |
| H9.5 i18n | done | `crates/kernel/phoenix-core/src/i18n.rs` |
| H10.1 batch runner + compressor | done | `crates/plugins/governance/phoenix-evals/src/{batch,compress}.rs` |
| H10.2 `/insights` | done | `crates/hosts/phoenix-cli/src/insights.rs` |
| H10.4 evals harness | done | `crates/plugins/governance/phoenix-evals/` (7 harnesses) |

Every phase is delivered. The row-by-row evidence lives in
[`docs/HERMES_AGENT_FEATURE_MATRIX.md`](HERMES_AGENT_FEATURE_MATRIX.md), under
the same evidence rule: a row is only `IMPLEMENTED` when a test or a recorded
run proves it.

---

## 5. Per-phase working agreement

1. **Contract first.** Every phase starts with a spec document under
   `docs/architecture/<phase>.md` and an ADR when it changes a boundary.
2. **Migration first.** Every new table is a numbered migration under
   `migrations/`; existing databases must upgrade cleanly.
3. **Tests are part of the deliverable.** Each phase states its exit evidence
   as a command that must pass. `cargo test --workspace` must stay green.
4. **No feature lands without its CLI/API surface** and its documentation.
5. **Feature parity claims require source evidence.** A row in
   `docs/HERMES_AGENT_FEATURE_MATRIX.md` is only marked `IMPLEMENTED` when a
   test or a recorded run proves it — the same rule the Codex program uses.
6. **Fail closed.** Anything that cannot be verified is reported as
   `unavailable`, never as working.

---

## 6. What we are deliberately not porting

| Excluded | Reason |
|---|---|
| Nous Portal, Tool Gateway | Vendor-specific subscription plumbing |
| Honcho dialectic user modelling | Not in the Hermes tree; a catalog plugin there |
| 28 messaging platform adapters | The adapter *interface* is the product; platforms are plugins |
| `pm/` package manager | Python/uv-specific |
| Update fleet, installer, MSIX/Termux packaging | Installer concerns, not agent concerns |
| Pet / sprite feature | Novelty, no agent capability |
| Hermes's Ink-based TUI renderer | Phoenix has its own ratatui TUI; port the *behaviour*, not the renderer |
| Python `ContextVar` profile scoping | An explicit `ProfileScope` struct is cleaner in Rust |
| `facade + siblings` file layout | A Python file-size ratchet; Rust modules get the same shape for free |
| `plugin-catalog/` entries (706) | A distribution channel, not a feature |
| `optional-skills/` (153) and `optional-mcps/` (69) | Content, not capability — but the *loader* is ported (H8) |

---

## 7. Reference map

| Phoenix artefact | Purpose |
|---|---|
| `docs/HERMES_AGENT_PARITY_PROGRAM.md` | This document — the locked scope |
| `docs/HERMES_AGENT_FEATURE_MATRIX.md` | Row-by-row feature ledger with evidence |
| `docs/research/hermes-agent-analysis.md` | The source analysis of the Hermes tree |
| `docs/research/hermes-self-evolution-analysis.md` | The earlier self-evolution port (already done) |
| `docs/self-evolution-feature-parity.md` | Self-evolution matrix |
| `docs/CODEX_PARITY_PROGRAM.md` | The Codex program this one mirrors |
| `THIRD_PARTY_NOTICES.md` | MIT attribution for Nous Research |
