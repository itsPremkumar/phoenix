# Phoenix slash commands — canonical inventory

This is the reference for every slash-command surface in the repository: what
each command does, where its behavior lives, and which seams are still open.
The **web API catalog** is the canonical execution surface — every command
below it is backed by a native handler or a real agent turn. Status in this
document reflects the 2026-11-12 command-set completion (goal/loop transitions,
schedule/memory/session families, workflow prompt commands).

## Surfaces

| Surface | Crate(s) | Notes |
| --- | --- | --- |
| **Web API + frontend** (canonical) | `phoenix-api`, `phoenix-memory`, frontend `apps/frontend` | `GET/POST /api/commands/*`; the composer palette is server-driven |
| Terminal TUI | `phoenix-agent-types::slash_commands`, `phoenix-agent-terminal-ui` | ~40-builtin client registry; 4 session commands forwarded to the daemon |
| CLI contract TUI | `phoenix-tui` (transcript) | 8 minimal commands, client-side |
| Brain-agent (experimental) | `phoenix-brain-agent` | model-invocable `slash_command` tool; excluded from the workspace build |

## Execution flow (web API)

`POST /api/commands/execute {command, context}` → strip leading `/`, split
name/arguments → `canonical_name` joins two-token family spellings → catalog
lookup (`builtin` + `alpha_system_catalog` + user `commands.toml`, operator
definitions win) → `review_gate` check → `CommandAction::System` runs its
native handler; `CommandAction::Prompt` becomes a real agent turn on
`context.thread_id`. Every response keeps the Alpha contract:
`status` / `command` / `output` / `data` / `autonomous_directives`.

Authentication: `Threads:Execute` permission; handlers scope all durable
state to `memory_owner_for_principal`. `config.commands.enabled` gates the
whole surface.

## System commands (native handlers, `command_handlers.rs`)

### Goal / loop family (durable goal loops, `goal_loop` table)

Goal loops are dispatched work (`GoalRepository` + the agent task worker).
States: `active`, `paused`, `satisfied`, `failed`, `exhausted`, `cancelled`.

| Command | Two-token | Does |
| --- | --- | --- |
| `/goal:create` | `/goal create <objective>` | Record a durable goal loop on `context.thread_id` |
| `/goal:status` | `/goal status [id]` | Show loop state, turns, verdicts; with turns when an id is given |
| `/goal:pause` | `/goal pause [id]` | `active → paused`; the agent driver stops continuing |
| `/goal:resume` | `/goal resume [id]` | `paused → active`; the driver continues from the last verdict |
| `/goal:cancel` | `/goal cancel [id]` or `/goal stop [id]` | `active\|paused → cancelled`; record and turns stay as history |
| `/goal:list` | `/goal list` | List the thread's goal loops |
| `/goal:decompose` | `/goal decompose <objective>` | Deterministic eight-dimension plan (no record written) |
| `/loop:start` | `/loop start <objective>` | Same record as `/goal create` — the dispatched goal-loop domain is the real loop surface |
| `/loop:status` | `/loop status [id]`, bare `/loop` | Read-only loop projection |
| `/loop:pause` / `/loop:resume` | `/loop pause [id]`, `/loop resume [id]` | Same transitions as the goal verbs |

Resolution order for id-bearing verbs: explicit id argument first, then the
request's `thread_id` context (its active loop). Transitions are validated
(`is_pausable` / `is_resumable` / `is_cancellable`); storage additionally
guarantees a judged turn can never resurrect a paused or cancelled loop.

### Schedule family (durable scheduled jobs + worker)

| Command | Two-token | Does |
| --- | --- | --- |
| `/schedule` | — | Create a job: `/schedule <5-field cron \| every N[m\|h\|d]> <command or prompt>`; `dry_run` context flag previews |
| `/schedule:list` | `/schedule list` | List jobs (id, state, schedule, next run, last status) |
| `/schedule:pause` | `/schedule pause <job-id>` | `active → paused`; the worker stops claiming occurrences |
| `/schedule:resume` | `/schedule resume <job-id>` | `paused → active` |
| `/schedule:remove` | `/schedule remove <job-id>` | Delete the job and its queue entries |
| `/schedule:runs` | `/schedule runs <job-id>` | Recent run history with status and details |

The family remap is arg-shape-guarded: `/schedule */15 * * * * list` is a
cron payload whose prompt starts with "list", so it creates a job instead of
listing.

### Memory family (durable substrate records)

| Command | Two-token | Does |
| --- | --- | --- |
| `/memory:remember` | `/memory remember <fact>` | Write one knowledge record (verbatim, owner-scoped) |
| `/memory:search` | `/memory search <query>` | Keyword + semantic search, scored hits |
| `/memory:forget` | `/memory forget <record-id>` | Withdraw one record; already-forgotten ids report no fresh success |

Bare `/memory` stays the prompt command that lists durable memories.

### Session family (conversation threads)

| Command | Two-token | Does |
| --- | --- | --- |
| `/session:list` | `/session list`, bare `/session`, `/sessions list` | List the owner's threads (newest first) |
| `/session:new` | `/session new [title]` | Create a thread; returns the id |

### Subagent / skills / ops

| Command | Two-token | Does |
| --- | --- | --- |
| `/subagent:spawn` | `/subagent spawn <role> <task>`, `/agent spawn <role>` | Register an async specialist contract; the batch worker owns execution |
| `/subagent:list` | `/subagent list`, `/agent list`, `/agent status` | Spawn contracts + managed subagents |
| `/skill:create` | `/skill create <name> [description: …]` | Create a skill through `phoenix_skills` |
| `/skill:list` | `/skill list` | Installed, bundled and custom skills |
| `/skill:test` | `/skill test <name>` | Validate file, frontmatter, secret posture |
| `/doctor` | — | Health probes: config, models, datastore, skills, workers |
| `/compact` | `/compress`, thread scope required | Durable compaction (summary state + append-only event) |
| `/security-review` | `/security review` | In-process probes, fail-closed verdict |
| `/security-audit` | `/security audit` | Installation security posture report |
| `/mode` | — | Show/set the unified execution mode |
| `/learn` | — | Turn a source into a skill-authoring turn |
| `/moa` | — | Arm a mixture-of-agents advisor panel (≤5 advisors) |
| `/usage` | — | Durable token and cost usage for the caller |
| `/boost` | — | Deterministic thinking-tier derivation for a task |
| `/grill-me` | — | One model turn interrogating a goal or plan |
| `/teamwork-preview` | — | Read-only roster/groups/swarms preview |
| `/self-heal` | — | Self-healing state diagnosis; applies nothing |

## Prompt commands (real agent turns)

`help`, `clear`, `model`, `approvals`, `diff`, `context`, `plan`, `checkpoint`,
`artifacts`, `effects`, `cron`, `review`, `cost`, and the 2026-11-12 additions
`swarm`, `research`, `code`, `verify`, `browser`, `mcp`. A prompt command's
text (plus the operator's arguments) is executed as a normal persisted agent
turn on the caller's thread — the same path as chat.

`compact`, `usage`, `doctor`, `memory`, `goal` exist in both lists; the merge
order (builtin ← alpha system ← user file) means the native System handler
wins for those names.

## Two-token family resolution (`canonical_name`)

Families: `skill|skills`, `loop` (bare → `loop:status`), `goal` (bare or free
text → the built-in prompt), `subagent|subagents|agent`, `security`,
`schedule` (verb + at most one id token), `memory|memories` (verbs only),
`session|sessions` (bare → `session:list`). Both `canonical_name` and
`remapped_arguments` derive from one `family_remapping` function so the name
and its remaining arguments can never disagree.

## Lifecycle auto-trigger coverage

`POST /api/commands/auto-trigger` maps natural language to catalog commands.
Every rule's target now resolves: `/goal create`, `/plan mode:auto`,
`/swarm create`, `/research deep`, `/code refactor`, `/verify tests`,
`/self-heal`, `/learn save`, `/cron create`.

## Other surfaces (open seams, unchanged this round)

- **Terminal TUI registry** — `CANONICAL_BUILTIN_SLASH_COMMANDS` in
  `phoenix-agent-types::slash_commands` (settings, model, effort, export, …).
  The four `SlashCommandExecution::Session` commands (`/compact`, `/refine`,
  `/goal`, `/autonomous`) are forwarded verbatim to the daemon as prompts;
  no Rust-side interpreter parses them yet. That seam is the natural place to
  expose this API catalog inside the TUI.
- **CLI contract TUI** — `phoenix-tui` transcript: `/quit`, `/exit`, `/clear`,
  `/help`, `/insights [run]`, `/model <name>`, `/approvals`, `/diff`.
- **Brain-agent** (experimental, excluded from the workspace build) —
  `src/tools/slash_command.rs` dispatches `/cd`, `/models`, `/usage`,
  `/doctor`, `/sessions`, `/goal`, `/profiles`, … as a model-callable tool,
  plus user-defined commands from `<brain>/commands.toml`.
- **Plugin seam** — plugins can contribute tools and namespaced HTTP routes
  (`ApiRouteContribution`) but there is no slash-command contribution seam
  yet; the natural extension points are the API catalog merge and
  `phoenix-agent-types::slash_commands`.
