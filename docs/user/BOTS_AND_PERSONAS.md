# Bots and personas

## What a bot is

A bot is a durable agent persona: a profile (role and specialty), capabilities,
an allowed toolset and skill set, a model preference, and health metadata. Bots
are executed by the same `AgentRunner` as any other agent, specialized for the
bot's configuration.

Bots are used by the web UI, the workforce/company surfaces, group chat and the
fleet.

## Managing bots

```powershell
phoenix bots list
phoenix bots --help        # 7 subcommands in the current CLI
```

In the web UI, bots appear under the Bots/Workforce views; each bot has a detail
view (`/bots/:name`).

## Persona model

- **Specialist role** (`phoenix-core`): the bot's function in the workforce.
- **Bot specialization**: model, tools, skills and budget overrides.
- **Personality overlay**: prompt-level personality applied when assembling the
  system prompt.
- **Health**: monitored and surfaced (the fleet/roster surfaces).

Phoenix does not use a "SOUL file" format; persona behavior is configuration
plus prompt overlays, and skills.

## Toolsets and skills

A bot can only see the tools and skills allowed by its profile. Tool calls
still pass permission policy and approvals; a bot cannot bypass them.

## Fleet, workforce and company

- `phoenix-fleet` is currently a thin surface (batches/supervision structs and a
  health/summary router).
- `phoenix-workforce` provides a roster and RBAC router; council and war-room
  types exist but are not yet runtime behavior.
- Company OS surfaces (departments, apex executive loops) are exposed in the
  API and UI.

## Group chat and messaging

Bots participate in group chat and messaging through `phoenix-groupchat` and
`phoenix-messages`, with activity feeds and direct threads.

## Related documentation

- [`AGENT_CREATION.md`](AGENT_CREATION.md)
- [`../architecture/MULTI_AGENT.md`](../architecture/MULTI_AGENT.md)
- [`../architecture/PLUGIN_SYSTEM.md`](../architecture/PLUGIN_SYSTEM.md)
