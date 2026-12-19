# Bot mode reference

The complete reference for bots: per-bot settings, lifecycle, bot mode in chat,
and the surfaces a bot participates in. It is written from the code; each claim
names the route or file that proves it. Anything the plans describe but the
product does not do yet is marked **planned**, or listed under
[What is not available yet](#what-is-not-available-yet).

Routes are Gateway-relative; the web client prefixes `/api`. `{bot_id}` accepts
a bot id or its name on most routes.

## What a bot is

A bot is a durable agent persona: one profile row plus resources keyed by its
durable bot id (memory scope, skill selection, toolsets, model, budget,
routines, inbox, learning ledger, canonical chat thread). It is not a process.
A turn runs through the same `AgentRunner` as any other agent, specialized for
the bot by `specialize_for_bot` (`crates/plugins/agents/phoenix-agent/src/lib.rs`).

The ownership contract, with the owner key of each resource, is in
[`../architecture/BOT_MODE_OWNERSHIP.md`](../architecture/BOT_MODE_OWNERSHIP.md).

## The bot record

`GET /api/bots/{bot_id}` returns the profile plus `usage` and
`unread_messages`. `GET /api/bots` lists bots with `?status=`, `?department=`
and `?limit=`.

| Field group | Fields | Source |
|---|---|---|
| Identity | `id`, `name` (handle), `display_name`, `role`, `department` | `crates/plugins/work/phoenix-bot/src/storage/projection.rs` (`bot_json`) |
| Lifecycle | `state`, `status`, `alive`, `paused`, `paused_reason`, `paused_at`, `dispatchable`, `archived_at` | same |
| Runtime | `model`, `soul`, `capabilities`, `toolsets`, `skills`, `budget`, `max_concurrency`, `version`, `metadata` | same |
| Liveness | `last_heartbeat_at`, `heartbeat_task_id`, `heartbeat_details`, `last_active` | same |

Two notes on the read:

- `capabilities`, `skills` and `toolsets` fall back to the role preset when the
  stored list is empty (`storage/projection.rs` calls `get_role_preset`). The
  same fallback is applied when a stored row becomes the runtime profile
  (`storage/surrealdb.rs`, `to_domain_bot`), so an empty stored list means the
  role preset's values in both places.
- `last_active` is projected from the row's `updated_at`.

The states are `active`, `sleeping`, `suspended` and `archived`
(`crates/kernel/phoenix-core/src/workforce.rs`, `BotState`). `active` and
`sleeping` are dispatchable; a bot is dispatchable only while it is not paused.

## Per-bot settings

### Profile and persona

`PATCH /api/bots/{bot_id}` accepts exactly `BotPatch`: `display_name`, `role`,
`soul`, `model`, `department`, `capabilities`, `toolsets`, `skills`, `budget`,
`max_concurrency`, `metadata` (`crates/kernel/phoenix-core/src/workforce.rs`).
The internal `name` and record `id` are not editable: links and the memory scope
key are built from them.

- **Role** is one of the specialist taxonomy `general`, `researcher`,
  `planner`, `architect`, `coder`, `reviewer`, `tester`
  (`phoenix-core/src/agent.rs`, `SpecialistRole`). An unknown role is stored
  verbatim but adds no role focus.
- **Persona** is composed at turn time from the stored `soul`, the role focus,
  the subagent preset's soul and guidelines, and any active focus modes
  (`crates/plugins/work/phoenix-bot/src/runtime/mod.rs`, `compose_soul`).
- The Settings tab's Instructions editor stores a soul, a Markdown instructions
  block and a personality preset name through the settings section below.

### Model

Model resolution has a fixed precedence (`crates/plugins/work/phoenix-bot/src/scope/models.rs`):

| Order | Source |
|---|---|
| 1 | The model requested on the run |
| 2 | The bot's model config (`bot_model_config`) |
| 3 | `bot.model` |
| 4 | The custom agent profile |
| 5 | The configured default |

A value of `inherit` or an empty string is not an answer and falls through.

- `GET/PUT/DELETE /api/bots/{bot_id}/model-config` read, set or clear the config;
  `POST /api/bots/{bot_id}/model-config/preview` validates a candidate.
- The config accepts `primary`, `fallbacks`, `sampling`, `counsel` and `mixture`
  only. Unknown keys, credential-shaped keys and unknown models are refused with
  an issue list (`crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`,
  `MODEL_CONFIG_KEYS`, `model_config_issues`). Limits: 5 fallbacks, 5 mixture
  references, 5 counsel members, 5 counsel rounds, 8 mixture workers; mixture
  strategies are `parallel` and `sequential`.
- Sampling values (`temperature`, `max_tokens`), `reasoning_effort` and
  `thinking_enabled` are read from `metadata.phoenix_custom_agent`
  (`runtime/mod.rs`, `BotService::resolve_model`).

### Skills: selected vs authored

Two separate sources, never merged:

| Source | Where | Behavior |
|---|---|---|
| Selected | `bot.skills` (shared catalogue) | Becomes the runner's skill allowlist. An empty stored list falls back to the role preset's skills; a selected skill not on disk is reported as `missing`, never enabled. `skills_unrestricted: true` in `metadata.phoenix_custom_agent` removes the allowlist (`runtime/mod.rs`, `allowed_skills`; `storage/surrealdb.rs`, `to_domain_bot`). |
| Authored | `<skills root>/bots/<bot-id>/` | Managed per bot by the API. The shared catalogue walk reserves `bots/` and never descends into it (`crates/plugins/tools/phoenix-skills/src/workspace.rs`). |

Turn-time skill discovery reads the global skill directories
(`<Phoenix home>/skills` and `<workspace>/.phoenix/skills`) and then filters by
the bot's allowlist (`phoenix-agent/src/lib.rs`, `discover_skills_off_thread`
plus the `allowed_skills` retain). It does not read the per-bot authored
workspace, so authored skills are managed but not injected into a turn yet.

Authored-skill routes (`crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`):

| Route | Action |
|---|---|
| `GET /api/bots/{bot_id}/skills` | Selected rows, authored rows with state, pending proposals |
| `POST /api/bots/{bot_id}/skills/distill` | Stage a distilled skill in this bot's workshop (pending review) |
| `POST /api/bots/{bot_id}/skills/authored/{skill_name}/enable` | Add to the bot's selection |
| `POST /api/bots/{bot_id}/skills/authored/{skill_name}/disable` | Remove from the selection |
| `DELETE /api/bots/{bot_id}/skills/authored/{skill_name}` | Archive the authored skill |
| `POST /api/bots/{bot_id}/skills/pending/{proposal_id}/approve` | Approve a staged proposal |
| `POST /api/bots/{bot_id}/skills/pending/{proposal_id}/reject` | Reject a staged proposal |

An authored skill is `enabled`, `disabled` or `missing`; a missing manifest can
never be enabled.

### Toolsets and capabilities

- `toolsets` are applied to the turn's identity (`TaskIdentity.toolsets`). The
  work toolsets `kanban`, `projects`, `messages` and `collaboration` are always
  appended (`crates/plugins/work/phoenix-bot/src/presets/defaults.rs`,
  `effective_toolsets`). Tool calls still pass permission policy and approvals.
- `capabilities` are a declaration. `GET /api/bots/{bot_id}/capabilities`
  reports the requested list, the known vocabulary and an `effect` of
  `not_measured`: no live ceiling is read, so `effective_capabilities`,
  `denied_capabilities` and `demoted_capabilities` are `null`, never a copy of
  the request (`crates/plugins/work/phoenix-bot/src/services/bot_service.rs`,
  `get_capabilities`). `PUT /api/bots/{bot_id}/capabilities` stores the
  declaration.

### Memory scope

The scope is declared in `metadata.memory_scope` and applied to the turn by
`specialize_for_bot` (`scoped_memory_scope`). No variant is downgraded.

| Declaration | Storage key | Meaning |
|---|---|---|
| `bot` (default), `private`, `own` | `bot:<bot id>` | Private to this bot. The default is persisted at creation. |
| `project:<id>` | `project:<id>` | Shared by everything working in that project |
| `shared:<name>` | `shared:<name>` | Shared by everything naming the same scope |
| `workspace`, `global` | `workspace` | The operator's workspace scope, only when explicitly named |

An absent, blank or unrecognized declaration resolves to the private bot
default, never the operator's workspace (`crates/plugins/work/phoenix-bot/src/scope/memory.rs`).

- `GET /api/bots/{bot_id}/memory` returns the declared scope, its key, the
  origin (`declared` or `default`), a measured item count and a page of live
  semantic facts.
- `DELETE /api/bots/{bot_id}/memory` clears the scope. The body must repeat the
  bot's id or name as `confirm`, and the operator workspace scope is refused
  even when the bot declares it.
- Recall from the Memory tab goes through `POST /memory/cognitive/recall`
  scoped to the bot's key.

### MCP servers, sandbox, channels

| Resource | State | Evidence |
|---|---|---|
| MCP servers | `metadata.mcp_servers` is declared and reported under `declared.mcp_servers` by `GET /api/bots/{bot_id}/capabilities`. The per-bot grant contract exists at the plugin layer - a deny-by-default allowlist where an ungranted server is neither listed nor dispatchable - but bot tool composition does not consume it and no route edits grants. MCP servers remain host configuration. | `crates/plugins/work/phoenix-bot/src/domain/bot.rs` (`mcp_servers`), `.../services/bot_service.rs` (`get_capabilities`), `crates/plugins/tools/phoenix-mcp/src/grants.rs` |
| Sandbox policy | `SandboxPolicy` models writable roots, denied reads, shell allowlist and network access. `BotSandboxPolicies` keeps one policy per bot id, and `ToolRegistry` authorizes shell programs and shell network against the bot's own policy when a `BotSandbox` is bound; an unregistered bot is refused, never given another bot's policy. No host route exposes a per-bot read or write, and no production caller binds one into the registry in this checkout - the scoped turn still carries the host policy as `process_policy`. | `crates/platform/security/phoenix-sandbox/src/bot.rs`, `.../policy.rs`; `crates/plugins/tools/phoenix-tools/src/lib.rs` (`BotSandbox`, `authorize_shell`, `authorize_shell_network`); `crates/plugins/agents/phoenix-agent/src/scoped.rs`; `frontend/src/components/bots/BotAccessTab.tsx` |
| Channels | The plugin keeps a per-identity binding table: one bot owns an external identity, a second bot's bind is refused, unbind is owner-checked, inbound routing resolves the owning bot, and `deliver_for_bot` refuses a target bound to another bot. The host exposes `GET/POST /api/channels/{channel}/bind-bot`, which stores the channel binding (`channel.bot_binding.v1:<channel>`) and the bot's channel list (`bot.channels.v1:<bot id>`); inbound channel messages are attributed to that bot. No HTTP route unbinds a bot from a channel in this build. | `crates/plugins/protocols/phoenix-channels/src/bindings.rs`, `manager.rs`; `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`; `crates/hosts/phoenix-api/src/routes/integrations/channels.rs` |

### Notification preferences

The per-bot notification layer is a plugin type: `BotNotificationPreferences` holds the owner defaults plus one preference set per bot id, and resolving a bot overlays its set on the owner defaults (`crates/plugins/proactive/phoenix-proactive/src/bot_preferences.rs`). The owner's master switches are a ceiling - a bot can mute itself but cannot unmute the owner - and an unknown bot is the typed `BotPreferenceError::UnknownBot`, never a silent owner-defaults decision. Owner defaults are served at `GET/PUT /api/proactive/notifications/preferences` (`crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`); no host route reads or writes the per-bot layer in this build.

### Subagent preset

`GET/PUT /api/bots/{bot_id}/subagent-preset` read and set
`metadata.subagent_preset`. A PUT is refused with 422 unless the preset is
contributed by an active subagent preset plugin; `null` clears it. At turn time
the preset's limits are applied after specialization
(`specialize_for_bot` calls `apply_subagent_preset_limits`).

### Budget and concurrency

- `budget` on the profile becomes the turn budget: `specialize` keeps the more
  restrictive of the runner's budget and the bot's. A bot budget must set at
  least one limit (`NewBot::validate`).
- `max_concurrency` is stored and reported, and team composition reads it as an
  agent's `load`. It is not enforced as a per-bot run semaphore at run
  admission in this build.

### Settings sections

`GET /api/bots/{bot_id}/settings`, `GET/PUT /api/bots/{bot_id}/settings/{section}`
store one JSON object per section. The nine sections are `general`,
`instructions`, `chat`, `memory`, `voice`, `tools`, `plugins`, `providers` and
`safety` (`BOT_SETTING_SECTIONS`, `bot_service.rs`). Writes are versioned:
`expected_version` that does not match the stored version is a 409 conflict and
the stored value is untouched. Responses are redacted; the `providers` section
is redacted on write too, so credential-shaped values never reach the database.

In this build the sections are stored and served; nothing in the agent runtime
reads them. The values a run actually uses come from the profile (model, soul,
skills, toolsets, budget, memory scope, subagent preset).

## Lifecycle

| Verb | Route | Behavior |
|---|---|---|
| Create / forge | `POST /api/bots` (also `/api/bots/forge`) | Validates name and role, refuses a duplicate name, creates the profile, persists the default memory scope. A refusal is a result (`ok: false`), not a created bot. |
| Auto-forge | `POST /api/bots/forge/auto` | Synthesizes a spec from a prompt, then creates it. Refuses an existing handle. |
| Template catalog | `GET /api/bots/templates` | The server's four starter templates |
| Export template | `GET /api/bots/{bot_id}/template` | Profile as JSON, scanned for secrets first; a dirty scan refuses the export |
| Import template | `POST /api/bots/template/import` | Scanned for secrets, then created with the template's name and metadata |
| Clone | `POST /api/bots/{bot_id}/clone` | Creates a new profile from the source's role, soul, model, capabilities, toolsets and skills. The route passes no metadata and no budget, so the clone starts with the default memory scope and no preset. |
| Clone engine | `POST /api/bots/{bot_id}/clone-engine` | Preview only: reports what a clone would carry; creates nothing |
| Ensure | `POST /api/bots/{bot_id}/ensure` | Existence check |
| Evolve | `POST /api/bots/{bot_id}/evolve` | Drafts a profile proposal from measured usage and events. The active profile is unchanged until an operator reviews it. |
| Smoke | `POST /api/bots/{bot_id}/smoke` | Four checks: has soul, has model, has capabilities, is active. `healthy` only when all four pass. |
| State | `POST /api/bots/{bot_id}/state` `{"state": ...}` | Transition within the state machine |
| Pause | `POST /api/bots/{bot_id}/pause` `{"reason": ...}` | Reason required |
| Resume | `POST /api/bots/{bot_id}/resume` | Clears the pause |
| Heartbeat | `POST /api/bots/{bot_id}/heartbeat` | Records the task id and details |
| Archive | `POST /api/bots/{bot_id}/archive` | Moves to `archived` and records the reason |
| Delete | `DELETE /api/bots/{bot_id}` | Removes the profile and its dependents in one transaction |

The state machine is `active ↔ sleeping ↔ suspended`, each also able to move to
`archived`. `archived` is terminal: `BotState::allowed_targets` returns no
target for it, so **unarchive is planned, not implemented** (the plan asks for a
reversible archive in `PHOENIX_BOT_MODE_ADVANCED_PLAN.md` §3.14).

Delete is a single SurrealDB transaction that also removes the bot's model
config, routines, settings, profile revisions and proposals, inbox messages,
thread roster rows, project crew rows, room member rows and swarm edges, and
clears the bot from task assignments
(`crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs`,
`delete_bot`).

The CLI exposes the read side: `phoenix bots list`, `show`, `health`,
`capabilities`, `performance`, `inbox`, `routines`
(`crates/hosts/phoenix-cli/src/ops/bots.rs`). An agent holding the
`bot_fleet_manage` tool can run the same verbs plus create, update, pause,
resume, archive, delete, model get/set/clear and routine create from a turn
(`crates/plugins/work/phoenix-bot/src/lib.rs`).

## Bot mode in chat

Bot mode means the chat's agent is a bot: the run is sent with
`assistant_id: <bot name>` and the Gateway specializes the runner for that bot
(`crates/hosts/phoenix-api/src/lib.rs`, `agent_for_run`). With no bot selected,
the default agent (shown as Phoenix) sends the id `lead_agent`.

How you get there:

| Control | Where | Effect |
|---|---|---|
| Bot menu | Chat header / workspace rail (`BotDropdownMenu`) | Sets the chat's active bot; history and projects are scoped to it. Its "Switch AI Agent" list starts with the default agent, Phoenix, which clears the selection. |
| Active-bot banner | Above the transcript | Shows the current bot; "Use default" clears it. |
| `@` palette row "Switch this chat's agent (bot mode)" | Composer | Sets the active bot (`frontend/src/lib/mention-palette.tsx`, `agent-mentions.ts`). |
| `@` palette row under "Bots — tag by handle" | Composer | Inserts `@bot:<handle>`: addresses the bot in the message without switching the chat's agent. |

Tag and switch are different rows on purpose and are never merged. Broad tags
`@role:<role>` and `@everyone` address several agents; a tag above the 32-target
fan-out ceiling is refused (`agent-mentions.ts`, `MAX_TARGETS_PER_MESSAGE`).

The bot's canonical chat thread is derived from its durable id
(`bot.canonical_thread.v1:<bot-id>`, UUIDv5), so restarts converge on one thread
per bot (`company_workforce.rs`). In the chat rail, a bot's workspace shows only
its threads and projects, and conversations can be pinned per thread
(`components/chat-shell/BotWorkspaceRail.tsx`).

The `bot_mode` execution choice is defined in the chat mode catalogue with the
limits `max_turns` and `max_wall_seconds` (`frontend/src/lib/chat-modes.ts`);
the backend reports whether each choice is available.

## Rooms and mentions

Group rooms dispatch bot turns durably: the room route writes one ledger record
per targeted bot and the managed runner executes it with the bot's identity,
then posts the reply through the reply admission keyed by
`(group, message, bot)` (`crates/plugins/work/phoenix-groupchat/src/bot_turns.rs`).

| Rule | Behavior |
|---|---|
| Sender | Only a human operator message spawns bot turns; a bot cannot trigger another bot |
| Room mode | This slice dispatches mention-mode rooms only; other modes are suppressed with a reason |
| Targets | Explicit `@handle` mentions that resolve to active members, or `@all` / `@everyone` for every active member |
| Speaker cap | Default 3, hard ceiling 8, from the room policy (`DEFAULT_MAX_CONCURRENT_SPEAKERS`, `MAX_CONCURRENT_SPEAKERS`) |
| Silence | `[SILENT]` or `NO_REPLY` suppresses turns |
| Eligibility | A paused, archived or non-dispatchable bot is skipped with its reason (`bot_turn_eligibility`) |
| Duplicates | The ledger record id is `message:bot`, so a replayed mention addresses the same record |

Acknowledgements, pause notices and turn failures are system notices, not chat
messages (`group_chat.rs`).

## Delegation and swarms

- A bot's subagent allowlist is `metadata.phoenix_custom_agent.allowed_subagents`
  when declared (`runtime/mod.rs`, `allowed_subagents`).
- A selected subagent preset supplies the role, prompt and child-run budget;
  host permissions stay authoritative. Managed subagents have their own routes
  under `/api/subagents` (list, create, get, update, cancel, plan, control,
  checkpoint, heartbeat, replace, result).
- Delegated children share the parent budget; the delegation policy owns the
  depth and concurrency limits.
- Swarm membership is explicit: `POST /api/swarms/{swarm_id}/members` with a
  `bot_id` and optional role, `DELETE /api/swarms/{swarm_id}/members/{bot_id}`
  (`workforce.rs`, `add_swarm_member` / `remove_swarm_member`). Swarms have their
  own state machine, plan, tasks, incidents, budget, governor and recovery
  routes under `/api/swarms`.

## Projects

`GET /api/bots/{bot_id}/projects` lists the projects whose crew contains the bot, with its crew role and membership
state (`company_workforce.rs`, `bot_projects`). A project whose crew cannot be
read is returned under `unreadable` with its reason - absence from the list is
not proof of non-membership for those.

A per-bot **home project** is implemented in the projects plugin as an optional assignment of one project to one bot:

| Route (plugin-relative) | Action |
|---|---|
| `GET /bots/{bot_id}/home-project` | Resolve the assignment: `assigned` with the project id, folder and instructions, or `no_home_project` naming the bot that was asked |
| `PUT /bots/{bot_id}/home-project` `{"project_id": "..."}` | Assign or reassign; the project must exist under the caller's owner (404 otherwise) |
| `DELETE /bots/{bot_id}/home-project` | Clear the assignment; 404 when the bot had none |

The projects plugin mounts its router at `/api/plugins/phoenix.projects.core/v1`, so the Gateway paths are `/api/plugins/phoenix.projects.core/v1/bots/{bot_id}/home-project` (`crates/plugins/work/phoenix-projects/src/api/router.rs`, `lib.rs`). The route keys on the bot id directly; it does not resolve a bot name. The assignment is one KV entry per bot, `plugin.projects.home.v1.<bot_id>` - the exact bot id completes the key, so a lookup can never read another bot's assignment (`.../storage/surrealdb.rs`). `HomeProjectResolution` is the typed answer: an unassigned bot, or one whose assigned project no longer exists, gets `NoHomeProject { bot_id }` and never another bot's project (`.../domain/home.rs`, `.../services/project_service.rs`). The assignment is API-level only: no tool action or turn-time code consumes it yet.

## Routines, inbox and DM

| Route | Action |
|---|---|
| `GET/POST /api/bots/{bot_id}/routines` | List or create routines |
| `GET/PATCH/DELETE /api/bots/{bot_id}/routines/{routine_name}` | Read, edit or delete one routine |
| `GET /api/bots/{bot_id}/routines/due` | Routines that are due now |
| `POST /api/bots/{bot_id}/routines/{routine_name}/run` | Deliver the routine's steps to the bot's inbox now |
| `POST /api/bots/{bot_id}/dm` | Send a direct message to the bot (`to`, `message`, optional `kind`, `swarm_id`, `correlation_id`) |
| `GET /api/bots/{bot_id}/inbox` | Read the inbox (`?unread_only=`, `?limit=`) |
| `POST /api/bots/{bot_id}/inbox/{message_id}/read` | Mark one message read |
| `POST /api/bots/{bot_id}/inbox/{message_id}/ack` | Acknowledge one message |

A routine is a scheduled task bound to the bot's canonical chat thread; the
Work tab renders the routine row and the live task row separately
(`components/bots/BotRoutinesPanel.tsx`).

## Screen takeover

`GET /api/bots/{bot_id}/screen` reports the takeover state, who holds it, when, the active thread and the browser
stream URL. `POST /api/bots/{bot_id}/screen/takeover` pauses the bot **first** and
only then records the takeover; `POST /api/bots/{bot_id}/screen/handback`
resumes the bot **first** and only then clears it. A failed pause or resume is an
error, never a success claim (`company_workforce.rs`, `bot_screen_status`,
`bot_screen_takeover`, `bot_screen_handback`).

## Learning ledger

The bot profile ledger is durable and keyed by bot id:

| Route | Action |
|---|---|
| `GET /api/bots/{bot_id}/profile/proposals` | List proposals (`?state=`, `?limit=`) |
| `POST /api/bots/{bot_id}/profile/proposals` | Create a proposal (`base_version`, optional `proposed_soul`, `rationale`, optional `evidence`) |
| `POST /api/bots/{bot_id}/profile/proposals/{proposal_id}/review` | Approve or reject (`approve`, optional `note`) |
| `GET /api/bots/{bot_id}/profile/revisions` | The revision timeline |
| `POST /api/bots/{bot_id}/profile/rollback` | Restore a revision (`revision`, `reason`) |

`POST /api/bots/{bot_id}/evolve` drafts a proposal from measured runs, error
events, pause/resume counts and unread inbox. Approval applies the soul through
the normal journaled path; a bot never rewrites its own soul without that
operator decision. The Learning tab renders proposals, review and the revision
timeline (`components/bots/BotEvolutionPanel.tsx`).

The durable ledger is keyed by bot id: proposals and revisions are stored as `bot_profile_proposal` / `bot_profile_revision` records carrying the bot id, and the routes above are registered in `crates/hosts/phoenix-api-company-workforce/src/workforce.rs` (`crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs`).

A separate runtime `BotLearningLedger` component exists in `crates/plugins/learning/phoenix-learning/src/bot_ledger.rs`. It partitions proposals, revisions and active revisions per bot id (`bots: BTreeMap<bot_id, BotLedger>`); row ids are local to a bot, so the same id in two bots never addresses across, and promote or rollback for one bot leaves another bot's rows and active revision unchanged. In this checkout it is in-memory with no durable store wired and no host route serves it, as recorded in
[`../architecture/BOT_MODE_OWNERSHIP.md`](../architecture/BOT_MODE_OWNERSHIP.md).

## Observability

| Surface | Route | What it reports |
|---|---|---|
| Events | `GET /api/bots/{bot_id}/events`, `GET /api/bots/events` | The bot event log (state changes, actions, actors) |
| Logs | `GET /api/bots/{bot_id}/logs` | Lines rendered from the bot event log only. A line carries its time, component `bot.events` and message; it has no severity, so no level is invented. |
| Performance | `GET /api/bots/{bot_id}/performance` | Reputation, success rate with its `basis` sentence, run counts, average duration, usage, routine counts |
| Health | `GET /api/bots/health/overview` | Fleet summary (healthy/stale/stalled/dead/sleeping/suspended/paused/archived), fleet score, per-bot liveness, kill switch |
| Kill switch | `GET/POST /api/bots/kill-switch` | The global flag, its reason and changed time, and the paused bots with reasons. When engaged, bot specialization is refused. |
| Doctor | `GET /api/bots/doctor` | Fleet diagnostics |
| Org chart | `GET /api/bots/organization-chart` | Departments and reporting structure |

Workers (`GET /api/workers`) report heartbeat age: `online` within 90 seconds,
`stale` after that, `unknown` without a heartbeat.

## What is not available yet

These are named in the plans or demanded by the product, but the code does not
do them in this build:

| Gap | What exists | Evidence |
|---|---|---|
| Authored skills are not injected into a turn | Workspace management, enable/disable, proposals; turn-time discovery reads only the global skill dirs | `phoenix-agent/src/lib.rs` skill discovery; `crates/plugins/tools/phoenix-skills/src/workspace.rs` |
| Per-bot MCP grants are not wired into the runtime | The deny-by-default grant contract (allowlist, exposure, gated dispatch) exists in `phoenix-mcp`; `metadata.mcp_servers` is declared and reported; no route edits grants and bot tool composition does not consume them | `crates/plugins/tools/phoenix-mcp/src/grants.rs`; `bot_service.rs` `get_capabilities` |
| Per-bot sandbox policy is not bound by the host | `BotSandboxPolicies` and tool-runtime shell/network enforcement exist; no route exposes them and no production caller calls `with_bot_sandbox` | `crates/platform/security/phoenix-sandbox/src/bot.rs`; `crates/plugins/tools/phoenix-tools/src/lib.rs`; `BotAccessTab.tsx` |
| Per-bot notification preferences are not exposed | The owner-over-bot overlay type and typed unknown-bot error exist; only the owner-level route is served | `crates/plugins/proactive/phoenix-proactive/src/bot_preferences.rs`; `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs` |
| Unarchive | `archived` is terminal | `BotState::allowed_targets` |
| Per-bot budget meter | Budget is applied; no spent-vs-cap meter route | plan §3.2 |
| Per-bot delegation policy editor | Subagent allowlist and preset exist; no policy editor | plan §3.10 |
| Durable runtime learning ledger | In-memory `BotLearningLedger`, partitioned by bot id | `crates/plugins/learning/phoenix-learning/src/bot_ledger.rs`; `BOT_MODE_OWNERSHIP.md` |
| Per-bot run concurrency semaphore | `max_concurrency` stored, shown, used as team load | plan §3.2, §3.10 |

## How to verify

| Feature | Check with | Expected |
|---|---|---|
| Bot exists and its record | `GET /api/bots/{bot_id}` or Bots → open a card | Profile with usage and unread count |
| Profile edit | Settings tab → Edit profile, or `PATCH /api/bots/{bot_id}` | Only `BotPatch` fields accepted; the page re-reads the server's answer |
| Persona | Overview tab → Identity / Soul | Soul text, role, department |
| Model resolution | Settings tab → Model config; `GET /api/bots/{bot_id}/model-config` | Resolved plan; invalid model refused with issues |
| Selected skills | Skills tab → Selected skills | State per skill: enabled, disabled or missing |
| Authored skills | Skills tab → Authored skills; `GET /api/bots/{bot_id}/skills` | This bot's workspace rows and pending proposals only |
| Toolsets and capabilities | Access tab → Capabilities; `GET /api/bots/{bot_id}/capabilities` | Requested list; `effect: not_measured`; no invented grant |
| MCP and sandbox | Access tab → MCP grants / Sandbox policy | Declared MCP servers; the grant contract is not wired; sandbox says no per-bot read |
| Channels | Access tab → Channels; `GET/POST /api/channels/{channel}/bind-bot` | Bindings naming this bot's id, or none; bind stores the channel's bot |
| Memory scope | Memory tab; `GET /api/bots/{bot_id}/memory` | Declared variant, key, origin, item count |
| Memory clear | Memory tab → Clear, or `DELETE /api/bots/{bot_id}/memory` | Refused for workspace scope or a wrong `confirm` |
| Subagent preset | Settings tab → Subagent preset; `GET /api/bots/{bot_id}/subagent-preset` | Preset id or null |
| Budget and concurrency | Overview tab → Ownership; `GET /api/bots/{bot_id}` | `budget` and `max_concurrency` as stored |
| Settings sections | Settings tab → any section; `GET /api/bots/{bot_id}/settings` | Stored sections and versions; a stale write is 409 |
| Lifecycle state | Overview tab, or `GET /api/bots/{bot_id}`; write with `POST /api/bots/{bot_id}/state` | Only transitions the state machine allows |
| Pause / resume | Bot Ops section, or `POST /api/bots/{bot_id}/pause` and `/resume` | Paused reason shown; dispatch stops |
| Smoke | Header → More → Run smoke | Four checks and the recorded verdict |
| Archive / delete | Header → More → Archive / Delete | Archive keeps the profile; delete removes it |
| Bot mode in chat | Chat → bot menu, or `@` → "Switch this chat's agent" | Banner names the bot; "Use default" clears it |
| Tag vs switch | `@` palette | Tag inserts `@bot:<handle>`; switch changes the chat agent |
| Rooms and mentions | Messages → room, mention a bot | One durable turn per targeted bot; speaker cap disclosed |
| Swarm membership | Team Ops section, or `POST /api/swarms/{swarm_id}/members` | Member row with role and state |
| Projects | Organization tab → Projects | Crew memberships with role and state |
| Home project | `GET/PUT/DELETE /api/plugins/phoenix.projects.core/v1/bots/{bot_id}/home-project` | `assigned` or `no_home_project` naming this bot; reassigning one bot leaves another's entry unchanged |
| Routines | Work tab → Routines; `/routines` | Routine row plus live task row |
| Inbox and DM | Work tab → Direct messages; `/inbox` | Messages, unread count, read/ack |
| Screen takeover | Settings tab → Screen; `/screen` | Takeover pauses first; handback resumes first |
| Learning | Learning tab; `/profile/proposals`, `/profile/revisions` | Proposal states, review, timeline, rollback; the runtime bot ledger has no route |
| Events and logs | Settings tab → Logs; `/events`, `/logs` | Event lines; no invented severity |
| Performance | Overview tab → Performance; `/performance` | Numbers with the `basis` sentence |
| Health and kill switch | Bots gallery health strip; `/api/bots/health/overview`, `/api/bots/kill-switch` | Summary counts, fleet score, paused bots with reasons |

## Related documentation

- [`BOTS_AND_PERSONAS.md`](BOTS_AND_PERSONAS.md)
- [`AGENT_CREATION.md`](AGENT_CREATION.md)
- [`../architecture/BOT_MODE_OWNERSHIP.md`](../architecture/BOT_MODE_OWNERSHIP.md)
- [`../architecture/MULTI_AGENT.md`](../architecture/MULTI_AGENT.md)
- [`../architecture/AGENT_RUNTIME.md`](../architecture/AGENT_RUNTIME.md)
- [`MEMORY_MANAGEMENT.md`](MEMORY_MANAGEMENT.md)
- [`TOOLS_AND_MCP.md`](TOOLS_AND_MCP.md)
- [`AUTOMATIONS.md`](AUTOMATIONS.md)
