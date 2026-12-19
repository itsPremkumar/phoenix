# Agent creation

## How agents come to life

An agent is not a separate process: the `AgentRunner` executes turns inside the
Phoenix server (or the CLI process for `phoenix exec`). You create agents by
configuring an identity and starting runs.

Three practical ways to run an agent:

1. **CLI, one turn**: `phoenix exec "your task"` (options: `-m` model,
   `--reasoning-effort`, `-s/--sandbox`, `--permission-mode`, `--json`,
   `--worktree`, `-C/--cd`, `--add-dir`, `--image`, `--output-schema`, …).
2. **TUI**: `phoenix tui` for an interactive session.
3. **API/UI**: create a thread and start a run
   (`POST /api/threads/{id}/runs/stream`), or use the web UI.

## Agent identity and specialization

Each run persists an agent identity, model and settings. A runner can be
specialized for a bot or a task: `specialize(identity, model, budget)` narrows
the model and budget, and `specialize_for_bot(bot)` applies the bot's soul,
skills allowlist, subagent allowlist, toolsets, model, budget, memory scope and
subagent-preset limits (`crates/plugins/agents/phoenix-agent/src/lib.rs`).

In chat, the run's `assistant_id` selects the bot. `lead_agent` or `default`
means no bot; any other value is resolved as a bot id or name, and an unknown
one is a 404 (`crates/hosts/phoenix-api/src/lib.rs`, `agent_for_run`).

## Creating a bot

Bots are the durable way to create repeatable agents. The creation paths are:

| Path | Route | Notes |
|---|---|---|
| Forge | `POST /api/bots` | Validates name and role, refuses a duplicate name, persists the default memory scope |
| Auto-forge | `POST /api/bots/forge/auto` | Synthesizes a spec from a prompt |
| Template | `GET /api/bots/templates`, then `POST /api/bots` with a template | The server owns the catalog |
| Import | `POST /api/bots/template/import` | Scanned for secrets first |
| Clone | `POST /api/bots/{bot_id}/clone` | Copies role, soul, model, capabilities, toolsets and skills; no metadata or budget, so the clone starts with the default memory scope and no preset |

In the web UI, bots are created from the Bots gallery ("Create a bot") with the
same forge. After creation, the profile is edited from the bot detail page
(`/bots/:name`) → Settings.

A created bot is not automatically verified: the forge runs no smoke probe, so
the response says `alive: true` for a created profile but `smoke_tested: false`.
Run `POST /api/bots/{bot_id}/smoke` to check it (soul, model, capabilities,
active state).

See [`BOTS_AND_PERSONAS.md`](BOTS_AND_PERSONAS.md) and
[`BOT_MODE_REFERENCE.md`](BOT_MODE_REFERENCE.md) for the full bot surface.

## Skills

Skills are `SKILL.md` manifests discovered from the global skill directories
(`<Phoenix home>/skills` and `<workspace>/.phoenix/skills`) and filtered per bot
by its selected skill list. They add instructions and tools to an agent without
changing code. `phoenix skills` manages installation and inspection.

A bot can also author skills in its own workspace
(`<skills root>/bots/<bot-id>/`), managed from the bot's Skills tab. Those are
isolated per bot but are not yet injected into a turn.

## Delegation

An agent can spawn children:

- `delegate` — child returns findings,
- `transfer` — child takes over the turn,
- `spawn` — background run collected later.

Children share the parent budget, respect max delegation depth and run under a
semaphore. A bot's `allowed_subagents` list and its subagent preset narrow what
it may delegate to; host permissions remain authoritative. Managed subagents
have their own routes under `/api/subagents`.

## Background agents

Scheduled jobs, the proactive engine, the superagent and the goal autopilot
start turns without a user present (approval-gated where configured). See
[`AUTOMATIONS.md`](AUTOMATIONS.md).

## A minimal recipe

1. Set a provider key in `.env` and a default model in `operator.toml`.
2. Run `phoenix exec "Summarize this repository"` from the repo root.
3. Refine with `-m <model>`, `--permission-mode`, or a bot profile.
4. Move repeatable behavior into a bot persona or a skill.

## Related documentation

- [`../architecture/AGENT_RUNTIME.md`](../architecture/AGENT_RUNTIME.md)
- [`../architecture/MULTI_AGENT.md`](../architecture/MULTI_AGENT.md)
- [`BOTS_AND_PERSONAS.md`](BOTS_AND_PERSONAS.md)
- [`BOT_MODE_REFERENCE.md`](BOT_MODE_REFERENCE.md)
- [`TOOLS_AND_MCP.md`](TOOLS_AND_MCP.md)
