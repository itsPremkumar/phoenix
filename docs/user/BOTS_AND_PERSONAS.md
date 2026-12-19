# Bots and personas

## What a bot is

A bot is a durable agent persona: one profile row plus a set of resources keyed
by its durable bot id. It is not a separate process. A turn runs through the
same `AgentRunner` as any other agent, specialized for the bot ("bot mode") by
`specialize_for_bot`, which applies that bot's soul, model, skill allowlist,
toolsets, budget and memory scope (`crates/plugins/agents/phoenix-agent/src/lib.rs`).

Bots are used by the web UI, the workforce and company surfaces, group rooms,
projects, swarms and channels. The full reference is
[`BOT_MODE_REFERENCE.md`](BOT_MODE_REFERENCE.md); the ownership contract is in
[`../architecture/BOT_MODE_OWNERSHIP.md`](../architecture/BOT_MODE_OWNERSHIP.md).

## What a bot owns

| Resource | Keyed by | Today |
|---|---|---|
| Profile and lifecycle | bot id (unique name per owner) | Editable through `PATCH /api/bots/{bot_id}` with the fields `BotPatch` accepts |
| Model and model config | bot id | Per bot; precedence request → model config → `bot.model` → custom agent → default |
| Skills | bot id | Selected from the shared catalogue; authored skills live in the bot's own workspace `<skills root>/bots/<bot-id>/` |
| Memory | bot's scope | `bot:<id>` (default), `project:<id>`, `shared:<name>` or explicit `workspace` |
| Toolsets and capabilities | bot id | Toolsets applied to the turn; capabilities are a declaration, not a measured grant |
| MCP servers | bot id | Declared in `metadata.mcp_servers` and reported; the deny-by-default grant allowlist exists in the MCP plugin but is not wired into the runtime |
| Sandbox policy | bot id | Per-bot policy registry and tool-runtime shell/network enforcement exist; no host route or composition binds them yet |
| Channel bindings | channel + bot | Per-identity bindings with owner-scoped unbind and bot-routed delivery; HTTP exposes `bind-bot` per channel |
| Learning ledger | bot id | Durable profile proposals, revisions and rollback per bot; the runtime `BotLearningLedger` is in-memory and partitioned by bot id |
| Notification preferences | bot id | Owner defaults plus per-bot overrides; an unknown bot is a typed error (plugin type, no route yet) |
| Home project | bot id | Optional assignment in the projects plugin (`plugin.projects.home.v1.<bot_id>`), served under `/api/plugins/phoenix.projects.core/v1` |
| Canonical thread | bot id | One chat thread derived from the bot id |
| Routines, inbox, DM | bot id | Per-bot routes |
| Project and swarm membership | project/swarm + bot | Shared containers; membership is explicit |

## Persona model

A bot's persona is assembled at turn time from:

- **Soul** (`soul`): the bot's own character text.
- **Role focus**: one specialist role - `general`, `researcher`, `planner`,
  `architect`, `coder`, `reviewer` or `tester` - adds its instruction to the
  soul (`crates/kernel/phoenix-core/src/agent.rs`, `SpecialistRole`).
- **Subagent preset**: a plugin-contributed role, prompt and guidelines.
- **Focus modes**: registered behavior modes appended as instructions.

The composition lives in `compose_soul`
(`crates/plugins/work/phoenix-bot/src/runtime/mod.rs`). Phoenix does not use a
"SOUL file" format; persona behavior is configuration plus prompt overlays and
skills.

## Toolsets and skills

A bot sees only the tools and skills its profile allows. Tool calls still pass
permission policy and approvals; a bot cannot bypass them.

- **Toolsets** come from the profile, and the work toolsets (`kanban`,
  `projects`, `messages`, `collaboration`) are always added.
- **Selected skills** are the shared catalogue entries named on the profile;
  they become the turn's skill allowlist. A profile that sets
  `skills_unrestricted` gets every catalogue skill.
- **Authored skills** are written in `<skills root>/bots/<bot-id>/` and managed
  through the Skills tab and API. They are isolated per bot - the bot id is
  validated as a path component and the shared catalogue walk reserves `bots/`
  (`crates/plugins/tools/phoenix-skills/src/workspace.rs`) - but they are not
  yet injected into a turn: turn-time discovery reads only the global skill
  directories.

## Lifecycle

The verbs are create/forge, auto-forge, template export/import, clone,
clone-engine (preview), ensure, evolve, smoke, state transition, pause, resume,
heartbeat, archive and delete. `active`, `sleeping` and `suspended` transition
between each other and to `archived`; `archived` is terminal. Delete removes the
profile and its dependents in one transaction.

From the CLI:

```powershell
phoenix bots list
phoenix bots show <bot>
phoenix bots health
phoenix bots capabilities <bot>
phoenix bots performance <bot>
phoenix bots inbox <bot>
phoenix bots routines <bot>
```

## Bot mode in chat

Picking a bot in the chat header (or the `@` palette row "Switch this chat's
agent (bot mode)") makes it the chat's agent: the run is sent with
`assistant_id: <bot name>` and the Gateway specializes the runner for it. The
active-bot banner shows the choice and "Use default" clears it.

The `@` palette keeps two different actions apart: **tagging** a bot inserts
`@bot:<handle>` into the message without changing the chat's agent, while
**switching** changes the chat's agent. Broad tags `@role:<role>` and
`@everyone` address several agents, up to the 32-target fan-out ceiling
(`frontend/src/lib/mention-palette.tsx`, `agent-mentions.ts`).

## Memory isolation

Each bot's memory scope is a storage key. The variants are:

| Declaration | Key |
|---|---|
| `bot` (default), `private`, `own` | `bot:<bot id>` |
| `project:<id>` | `project:<id>` |
| `shared:<name>` | `shared:<name>` |
| `workspace`, `global` | `workspace` (only when explicitly named) |

An undeclared bot is private to itself, never silently sharing the operator's
workspace memory (`crates/plugins/work/phoenix-bot/src/scope/memory.rs`).
Clearing memory requires confirming the bot's id or name, and the operator
workspace scope cannot be cleared on a bot's behalf.

## What is not available yet

- Authored skills are managed but not injected into a turn.
- Per-bot MCP grants exist as a plugin contract (a deny-by-default allowlist in
  `crates/plugins/tools/phoenix-mcp/src/grants.rs`) but are not wired into bot
  tool composition; MCP servers are still host configuration.
- Per-bot sandbox policy exists as a plugin registry
  (`crates/platform/security/phoenix-sandbox/src/bot.rs`) and the tool runtime
  enforces it for shell and network when bound, but no host route or composition
  binds it yet, so the host/turn policy still applies.
- Per-bot notification preferences exist as a plugin type
  (`crates/plugins/proactive/phoenix-proactive/src/bot_preferences.rs`) but no
  route exposes them.
- A home project can be assigned and resolved through the projects plugin API,
  but no tool action or turn-time code consumes it yet.
- Unarchive, a per-bot budget meter and a per-bot delegation policy editor are
  planned in `PHOENIX_BOT_MODE_ADVANCED_PLAN.md`.
- The runtime `BotLearningLedger` is in-memory (though partitioned by bot id);
  the durable learning record is the profile proposal/revision ledger.

See [`BOT_MODE_REFERENCE.md`](BOT_MODE_REFERENCE.md#what-is-not-available-yet)
for the full list with evidence.

## How to verify

| Check | Where |
|---|---|
| The profile and its state | `GET /api/bots/{bot_id}`, or Bots → open a bot |
| Memory scope | Memory tab, or `GET /api/bots/{bot_id}/memory` |
| Skills, toolsets, capabilities | Skills and Access tabs |
| Bot mode in chat | Chat → bot menu, or `@` → switch row |
| Health and kill switch | Bots gallery, or `GET /api/bots/health/overview` and `/api/bots/kill-switch` |

The reference has the complete table.

## Related documentation

- [`BOT_MODE_REFERENCE.md`](BOT_MODE_REFERENCE.md)
- [`AGENT_CREATION.md`](AGENT_CREATION.md)
- [`../architecture/BOT_MODE_OWNERSHIP.md`](../architecture/BOT_MODE_OWNERSHIP.md)
- [`../architecture/MULTI_AGENT.md`](../architecture/MULTI_AGENT.md)
- [`../architecture/PLUGIN_SYSTEM.md`](../architecture/PLUGIN_SYSTEM.md)
