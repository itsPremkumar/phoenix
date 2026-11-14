# Phoenix Slash Commands V2 — Complete Command Catalog Plan

Goal: a complete, world-class slash-command system covering every surface of
the platform — chat, bots, kanban, messages, projects, companies, files,
memory, governance — benchmarked against Claude Code, Hermes Agent Bot Mode,
OpenCode, and Letta.

**Baseline**: Phoenix already ships ~40 native system commands + ~18 prompt
commands (see `docs/SLASH_COMMANDS.md`) with two-token family resolution and
the `POST /api/commands/execute` contract. This plan does NOT replace that —
it fills the gaps the industry leaders have and Phoenix doesn't, and upgrades
prompt commands to native handlers where they are hot paths.

**Design rule** (2026 best practice): slash commands are lightweight shortcuts
for frequent operations; anything multi-step becomes an agent turn. Native
`System` handlers for durable state reads/writes; `Prompt` commands only when
a model must reason.

---

## Family: fleet / bots (Hermes Bot Mode parity — NEW)

| Command | Type | Does | Status |
|---|---|---|---|
| `/bots` | System | Fleet roster: state, unread, latest message (reads `/api/bots/roster`) | **NEW** |
| `/bot create <name> <role>` | System | Transactional forge | NEW (forge route exists) |
| `/bot pause <name>` / `/bot resume <name>` | System | Lifecycle transitions | NEW |
| `/bot delete <name>` | System | Remove bot (already implemented route) | NEW |
| `/bot evolve <name>` | System | Trigger the self-improvement engine | NEW |
| `/bot inbox <name>` | System | Latest inbox messages + unread | NEW |
| `/bot routines <name>` | System | List routines + run-now | NEW |
| `/bot skills <name> [add <skill>]` | System | Capability scope read/update | NEW |
| `/fleet health` | System | Fleet health overview | NEW |
| `/fleet pause [reason]` | System | Engage/release the kill switch | NEW |

## Family: board / kanban (NEW)

| Command | Type | Does |
|---|---|---|
| `/board` | System | Board metrics + column counts |
| `/card create <title>` | System | Create a card (defaults: todo, board from context) |
| `/card move <id> <status>` | System | Move with audit note |
| `/card list [status]` | System | Filtered card list with overdue/stale flags |
| `/card done <id>` | System | Move to done (dependency-enforced) |
| `/card time <id> <minutes>` | System | Log work time |
| `/recurring list` / `/recurring set <title>` | System | Recurring card definitions + due state |

## Family: rooms / messages (NEW)

| Command | Type | Does |
|---|---|---|
| `/rooms` | System | List rooms with unread counts |
| `/room create <name> [members]` | System | Create from template or plain |
| `/say <message>` | System | Post to the current room |
| `/escalate <subject>` | System | Structured escalation |
| `/poll <question> <opt1;opt2>` | System | Create a room poll |
| `/pin <message-id>` | System | Pin + create durable link |
| `/routemode <lead\|everyone\|auto\|broadcast>` | System | Set routing/broadcast mode |

## Family: projects (NEW)

| Command | Type | Does |
|---|---|---|
| `/projects` | System | List projects with folder/company |
| `/project create <name>` | Prompt | Create + open the folder picker |
| `/project bind <id> <folder>` | System | Validate + bind a local folder |
| `/files [subpath]` | System | List the project's bound folder |
| `/milestone <title>` | Prompt | Record a milestone decision |

## Family: company (NEW)

| Command | Type | Does |
|---|---|---|
| `/company` | System | Company overview: charter, headcount, open work |
| `/company tick` | System | Run a governance loop tick |
| `/hire <bot> <role>` | System | Hire a bot into the company |
| `/work <title>` | System | Create a company work item |

## Family: sessions / context (industry parity — NEW)

| Command | Type | Does |
|---|---|---|
| `/resume [thread-id]` | System | List/resume past threads (Letta/Claude parity) |
| `/undo` | System | Revert the last user message + agent file effects (OpenCode parity) |
| `/export [format]` | System | Transcript export (md/json) — file download |
| `/context` | System upgrade | Token budget breakdown: system/prompt/history/tools |
| `/clear` | System upgrade | Clear the visible thread (durable history stays) |

## Family: tools / permissions / config (industry parity — NEW)

| Command | Type | Does |
|---|---|---|
| `/tools` | System | Registered tools per bot/session with enable state |
| `/tools off <name>` | System | Disable a tool (capability scope) |
| `/permissions` | System | Current approval policy + pending approvals |
| `/permissions auto` | System | Set autonomy tier (T0–T4) |
| `/config` | System | Effective config summary (models, security, commands) |
| `/mcp` | System | MCP server connections + tools |

## Family: evolution / self-improvement (Phoenix-unique — NEW)

| Command | Type | Does |
|---|---|---|
| `/evolve [bot]` | System | Same engine as `/bot evolve`, from chat context |
| `/evolution <bot>` | System | Proposal ledger + soul revision timeline |
| `/consolidate [bot]` | Prompt | Memory consolidation turn |

## Upgrades to existing commands

| Command | Upgrade |
|---|---|
| `/cost` | Prompt → **System** (usage repository, per-bot breakdown) |
| `/review` | Prompt → **Prompt+native hybrid**: gather the diff natively, review as an agent turn |
| `/model` | Prompt → **System** (model catalog read/set via model router) |
| `/help` | Prompt → **System** (server-driven catalog — the palette already has it; expose in chat) |

---

## Implementation approach

1. **Where the code lives**: every new System command is a handler in
   `command_handlers.rs` (or a new `command_handlers_fleet.rs` module) +
   a catalog entry in the commands module. The two-token resolver gains the
   families `bots|bot`, `fleet`, `board|card`, `rooms|room`, `projects|project`,
   `company`, `tools`, `permissions`, `evolve|evolution`.
2. **Reuse over new paths**: every handler delegates to the routes built this
   session — `/api/bots/roster`, `/api/plugins/phoenix.kanban.core/v1/*`,
   `/api/groups/*`, `/api/workspace/fs/*`, `/api/bots/{id}/evolve`,
   `/api/bots/{id}/routines/{name}/run`. No new durable writes outside the
   canonical stores.
3. **Frontend**: the composer palette is already server-driven — new catalog
   entries appear automatically. Chat bubble rendering: System responses render
   in the existing tool-card surface.
4. **Order of work**:
   - Batch 1 (fleet + board + rooms — the five-system coverage): `/bots`,
     `/bot *`, `/fleet *`, `/board`, `/card *`, `/rooms`, `/room *`, `/say`,
     `/escalate`, `/poll`, `/routemode`
   - Batch 2 (projects + company): `/projects`, `/project *`, `/files`,
     `/company *`, `/hire`, `/work`
   - Batch 3 (industry parity): `/resume`, `/undo`, `/export`, `/context`,
     `/clear`, `/tools`, `/permissions`, `/config`, `/mcp`, `/evolve`,
     `/evolution`, `/consolidate`
   - Batch 4 (upgrades): `/cost`, `/review`, `/model`, `/help` → native

## Guardrails

- Every handler goes through `review_gate` + `Threads:Execute` exactly like
  the existing catalog — no command escapes governance.
- Destructive verbs (`/bot delete`, `/card done`, `/undo`) carry the same
  confirmation rules their HTTP routes enforce.
- Two-token resolution keeps arg-shape guarding (`/schedule` precedent) so
  `/card create` and `/card list` can never confuse a title with a verb.
