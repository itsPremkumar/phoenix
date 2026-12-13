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
specialized for a bot or a task (`specialize(identity, model, budget)`,
`specialize_for_bot(bot)`), narrowing the model, toolset, skills and budget.

## Personas and bots

A bot is a configured persona: name, profile, capabilities, allowed toolset and
skills, and a health state. Bots are the durable way to create repeatable agents
(see [`BOTS_AND_PERSONAS.md`](BOTS_AND_PERSONAS.md)).

## Skills

Skills are `SKILL.md` manifests discovered from skill directories and filtered
per bot. They add instructions and tools to an agent without changing code.
`phoenix skills` manages installation and inspection.

## Delegation

An agent can spawn children:

- `delegate` — child returns findings,
- `transfer` — child takes over the turn,
- `spawn` — background run collected later.

Children share the parent budget, respect max delegation depth and run under a
semaphore.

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
- [`TOOLS_AND_MCP.md`](TOOLS_AND_MCP.md)
