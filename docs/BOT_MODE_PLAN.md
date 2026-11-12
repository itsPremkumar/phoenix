# Bot mode: one bot, one owner, everything it says it has

`phoenix-bot` is the crate that holds the bot. It was also the crate that held the
*least* of the bot: the profile was there, and everything that makes a profile a
working agent — the soul it speaks with, the skills it may use, the model it
runs on, the memory it remembers in — lived in three other crates, and the rules
that decide what a bot may do lived in the HTTP host and in the agent.

This plan finishes the bot and gives it one owner. It deletes no feature: every
name that exists today still exists, and every capability that exists today still
works. What changes is *which crate holds the truth*.

## Where this stands

| Part | What | Status |
| --- | --- | --- |
| 0 | the bot profile is a concern the gates watch | **done** — G7 reports one owner |
| 1 | one vocabulary | **done** — one `BotState`, one `BotPatch`, one `BotRepository` name, one kill switch, one roster; the focus modes and the bot directory moved into the bot crate; "mode" is now "state" |
| 2 | the bot crate owns the bot | **done** — the lifecycle, the soul, the forge, the health, the performance, the inbox, the model configuration and the routines are the bot crate's; the host asks for them; the agent applies the bot's plan |
| 3 | memory, skills, models, soul | **done** — the scope module owns the rules; the engines stay where they are and are joined, not copied; a bot that declares a scope of its own gets its own memory partition |
| 4 | truthful surfaces | **done** — the heartbeat is written, the health is measured, the performance is measured, the forge reports what it did |
| 5 | reachability | **done** — `phoenix bots` exists; the plugin's own routes serve every advertised capability |
| 6 | the gates | **done** — G13, G14, G15, G16, G17 |

The gate says it: **the bot profile concern has one owner**, and **every public
symbol in the bot crate is reached by somebody** — G15 is at zero.

### What the work found

Two bugs that were hiding the bot, both pre-existing:

* **A bot could be created and never found again.** The store was opened under
  one owner label and the turn ran as another, and a scoped turn re-scopes every
  repository to the request's owner. The bot was there; the turn could not see
  it. The label is one constant now, and G17 says the local label may not be
  written as a literal — twenty-six places wrote it as one.
* **The heartbeat was never written.** `POST /api/bots/{id}/heartbeat` answered
  `unavailable`, so nothing could ever say a bot was alive and the fleet's
  liveness was a guess.

### What is still owed

* The host's bot routes still read the rows directly in 47 places. The *logic*
  moved to the bot crate and five handlers already ask it; the rest are reads
  waiting to become service calls.
* A bot reads its own memory partition, not the owner's as well. The owner
  stays readable to the *operator*; the bot does not read it.
* One scoped test still fails — `a_real_scoped_turn_preserves_the_request_and_uses_the_worker_checkout`
  — with `thread does not exist for run owner`. It failed on the commit before
  this work too, and it is not the bot's fault: the turn's fixture creates a
  thread the run cannot find.

---

## What the survey says, measured

| | |
| --- | --- |
| Crates that mention bots in code | 28 (27 outside the experimental zone) |
| Crates that declare a bot **domain type** | 4 (`phoenix-bot`, `phoenix-core`, `phoenix-storage-surrealdb`, `phoenix-agent`) |
| Bot HTTP routes in the host | **73** (47 enterprise + 26 in `workforce.rs`) |
| Lines of bot business logic in the HTTP host | **7 753** (`workforce.rs` 3 883 + `routes/enterprise/workforce.rs` 3 870) |
| Public names in `phoenix-bot` | 98 |
| …of those, with no consumer anywhere | 17 |
| Files in `phoenix-bot` with a test | **2 of 25** |
| `phoenix-bot`'s own HTTP routes called by anyone | **0** |
| `phoenix-bot`'s registered service resolved by anyone | **0** |
| Bot types that disagree with each other | 5 pairs |
| Bot facts returned that are constants, not measurements | 6 |

### The five disagreements

| Concept | Two owners | They disagree how |
| --- | --- | --- |
| **Bot state** | `phoenix-core::BotState` (Active, Sleeping, Suspended, Archived) and `phoenix-bot::BotState` (Active, **Paused**, Suspended, Archived, **Dead**) | `"paused"` parses in one and is *asserted invalid* in the other. `is_dispatchable()` differs: one counts `Sleeping`, the other does not. The storage layer writes `active`/`sleeping`/`archived` — so `Paused` and `Dead` are **unreachable branches**, and `HealthSummary.paused`/`.dead` are permanently `0`. |
| **Bot repository** | `phoenix-storage-surrealdb::BotRepository` (17 methods, the real one) and `phoenix-bot::storage::BotRepository` (7 methods) | The 7-method one shadows the name and re-declares the patch type. |
| **Bot patch** | `phoenix_storage_surrealdb::BotPatch` (typed `Budget`) and `phoenix-bot::BotPatch` (loose `Value`) | The loose one silently turns a malformed budget into an **unlimited** budget. |
| **Kill switch** | `phoenix-bot::KillSwitchState`, `phoenix_storage_surrealdb::KillSwitchRow` (durable), `phoenix-proactive`'s in-process `AtomicBool` | Three representations; the bot's fleet health reports `kill_switch: false` while the durable switch is engaged. |
| **Roster** | `phoenix-bot::BotProfile` (durable), `phoenix-workforce::WorkerSpec` (in-memory), `phoenix-agent-types::AgentRosterEntry` (session roster) | Three things named "a list of agents". |

### The six constants that are not measurements

| Where | What it returns | The truth |
| --- | --- | --- |
| `phoenix-bot` `get_performance` | `reputation_score: 100`, `reputation_tier: "gold"`, `success_rate_percent: 100.0`, `avg_duration_seconds: 1.2`, `basis: "verified_runs"` | A `bot_usage_totals` query over `usage_record`/`run` **exists in the storage layer and is never called**. |
| `phoenix-api` `bot_performance` | the same 100 / gold / 100.0 | The same lie, in a second place. |
| `phoenix-bot` `get_health_overview` | `stale: 0`, `stalled: 0`, `sleeping: 0`, `dead: 0`, `kill_switch: false`, `seconds_since_heartbeat: None` | All of it is computable from the rows that are already there. |
| `phoenix-bot` `get_inbox` | `messages: []` always; both filters ignored; a DB error becomes "0 unread" | The `agent_message` table has the messages. |
| `phoenix-bot` `get_capabilities` | `requested == effective == capabilities`; `denied: []`; `demoted: []`; `memory_scope: "workspace"`; `mcp_servers: []` | The host knows which capabilities it denied. |
| `phoenix-bot` `api::handlers::get_bot` | injects `"unread_messages": 0` and `"usage": {runs:0,…}` into the profile | The counts exist. |

### The three things called "bot mode"

| # | What it is | Where | Reachable from the UI? |
| --- | --- | --- | --- |
| 1 | A **chat-agent switch** badge | `apps/frontend/src/lib/agent-mentions.ts:249` | yes — the Composer's `Bot mode` entry |
| 2 | A **behaviour mode**: a bounded focus instruction | `phoenix-agent/src/bot_modes.rs`, `metadata.behavior_mode` | no |
| 3 | A **lifecycle projection** | `GET /api/bots/{id}/mode` | **no caller anywhere** — and it emits `"paused"` and `"paused_reason"` twice, from a copy-pasted block |

### And the one that is missing

**A bot has no memory of its own.** `DeclaredScope.memory_scope` exists and is
hard-coded to `"workspace"`. The runner's memory scope is
`sha256(owner_id, scope_id, root)` where `scope_id` is the *project*, not the bot.
Two different bots on the same owner and project share one memory partition. The
only per-bot durable memory that exists is `phoenix-journal`'s `bot_work_journal`
tool — a capability-ledger collection keyed by `sha256(bot_id)`, living in a
memory crate rather than the bot's.

---

## The rule everything follows

> A bot is an operator-owned agent profile with its own **identity, soul, skills,
> model, memory, tools, budget, health, inbox, routines and history**.
> `phoenix-bot` owns all twelve. Every other crate either *asks* `phoenix-bot`
> for the answer, or *hands* `phoenix-bot` a value it owns.

The direction of the edges is fixed and checked by a gate:

```
phoenix-core          the vocabulary (BotState, BotProfile, BotSpecialization)
      ▲   ▲
      │   └── phoenix-agent      executes a bot's plan; asks phoenix-bot for it
phoenix-bot ──────────┐
      ▲              └── phoenix-skills / phoenix-memory / phoenix-models
      │                        (reused, not reimplemented)
phoenix-storage-surrealdb      the rows, the owner scope, the queries
```

`phoenix-bot` **must never** depend on `phoenix-agent`. The bot decides; the agent
executes. Verified against the workspace: `phoenix-bot`'s current dependencies
(`plugins`, `core`, `kanban`, `proactive`, `storage`) reach no agent crate, and
`phoenix-agent → phoenix-bot` introduces no cycle.

---

## Where the bot mode lives

**One folder: `crates/plugins/work/phoenix-bot/`.**

Not a new family, not a new top-level directory. The `work` family already *is*
the "a bot does work" family:

| Crate in `work/` | What it owns |
| --- | --- |
| **`phoenix-bot`** | **the bot** |
| `phoenix-kanban` | the board the bot works on |
| `phoenix-company` | the organisation the bot belongs to |
| `phoenix-projects` | the project the bot is on |
| `phoenix-messages` | how bots talk |
| `phoenix-groupchat` | the conversations they have |
| `phoenix-deliverables` | what a bot delivers |
| `phoenix-company-workspace` | the scoped model that ties them together |

A bot is a worker in exactly that world, so `work/` is its family.

And **one plugin is one crate is one folder** — across all 14 families there is
not a single plugin that spans two crates. The bot mode follows the same rule:
one crate, many modules.

### The layout

```
crates/plugins/work/phoenix-bot/
├── Cargo.toml                    # + phoenix-skills (one new edge; skills depends on core only)
├── README.md                     # what a bot is, in one page
└── src/
    ├── lib.rs                    # the plugin: manifest, activate, the bot_fleet_manage tool
    │
    ├── domain/                   # the bot's words — one home
    │   ├── mod.rs
    │   ├── bot.rs                # BotProfile, BotPatch   (+ re-export core's BotState)
    │   ├── capabilities.rs       # CapabilityScope, KnownCapability, DeclaredScope
    │   ├── soul.rs               # ProfileRevision, ProfileProposal, RollbackRequest
    │   ├── health.rs             # BotHealthRow, HealthSummary, FleetHealthOverview
    │   ├── performance.rs        # BotPerformance, BotUsage
    │   ├── comms.rs              # InboxMessage, BotInbox, BotChatSummary
    │   ├── routines.rs           # BotRoutine
    │   └── kill_switch.rs        # KillSwitchState
    │
    ├── scope/                    # THE FOUR THINGS A BOT OWNS
    │   ├── mod.rs                # BotScope — the trait the host binds
    │   ├── memory.rs             # BotMemoryScope: Workspace | Project | Bot | Shared
    │   ├── skills.rs             # skill binding, and unknown-skill reporting
    │   ├── models.rs             # the model precedence rule, in one place
    │   └── tools.rs              # toolsets and capability resolution
    │
    ├── soul/                     # the soul engine
    │   ├── mod.rs                # compose()
    │   └── service.rs            # revisions, proposals, review, rollback
    │
    ├── runtime/                  # the plan the agent applies
    │   ├── mod.rs
    │   └── specialization.rs     # BotSpecialization, plan_for()
    │
    ├── modes/                    # MOVED from phoenix-agent/src/bot_modes.rs
    │   └── mod.rs                # BotFocusMode, BotFocusModeRegistry, the plugins
    │
    ├── identity/                 # who a bot is
    │   ├── mod.rs
    │   ├── presets.rs            # MOVED from src/presets/defaults.rs
    │   └── forge.rs              # MOVED from src/forge/mod.rs
    │
    ├── services/                 # the whole lifecycle
    │   ├── mod.rs
    │   └── bot_service.rs
    │
    ├── api/                      # the one HTTP surface
    │   ├── mod.rs
    │   ├── router.rs
    │   └── handlers.rs
    │
    ├── storage/                  # the adapter onto the durable rows
    │   ├── mod.rs
    │   └── surrealdb.rs
    │
    └── ticket_worker/            # RENAMED from src/superagent/
        ├── mod.rs
        ├── kanban_dispatch.rs
        ├── report_verification.rs
        └── worker_loop.rs
```

### What moves, and from where

| From | To | What |
| --- | --- | --- |
| `phoenix-agent/src/bot_modes.rs` | `phoenix-bot/src/modes/` | the focus-mode registry and its plugins |
| `phoenix-agent/src/bots.rs` | *deleted* | `BotDirectory` — the service **is** the directory |
| `phoenix-agent/src/lib.rs` — the seven `bot_*` helpers | `phoenix-bot/src/runtime/specialization.rs` | soul, toolsets, skills, subagents, model settings, thinking, budget |
| `phoenix-agent/src/lib.rs` — `bot_profile_soul` | `phoenix-bot/src/soul/mod.rs` | `compose()` |
| `phoenix-bot/src/forge/` | `phoenix-bot/src/identity/forge.rs` | the forge |
| `phoenix-bot/src/presets/` | `phoenix-bot/src/identity/presets.rs` | the role presets |
| `phoenix-bot/src/superagent/` | `phoenix-bot/src/ticket_worker/` | the ticket worker (renamed) |
| `phoenix-api/src/workforce.rs` — the bot logic | `phoenix-bot/src/services/` | create, pause, resume, archive, heartbeat, events, soul lifecycle, inbox, DM, templates, doctor, routines, model config, kill switch |
| `phoenix-api/src/routes/enterprise/workforce.rs` — the bot handlers | `phoenix-bot/src/api/handlers.rs` | the handlers; the host keeps thin adapters |
| `phoenix-workforce/src/bots.rs` | *deleted* | dead re-exports |

### What stays where, and is *joined* rather than moved

The four things a bot owns are **not reimplemented inside the bot**. The bot owns
the *rule*; the engine that already exists keeps the *work*.

| Stays | Why it does not move |
| --- | --- |
| `crates/kernel/phoenix-core/src/workforce.rs` — `BotState`, `SwarmState` | `phoenix-storage-surrealdb` uses them. A kernel crate cannot depend on a plugin. |
| `crates/plugins/tools/phoenix-skills/` | the real skill library. `phoenix-bot` resolves names against it — one new dependency, and `phoenix-skills` depends on nothing but `core`. |
| `crates/plugins/memory/phoenix-memory/` | the real memory engine. `phoenix-bot` computes the bot's scope; the memory service implements it. |
| `crates/plugins/models/phoenix-models/` | the real catalog and router. |
| `crates/plugins/memory/phoenix-journal/` | the bot work journal's implementation. |
| `crates/platform/storage/phoenix-storage-surrealdb/` | the rows, the queries, the owner scope. |
| `crates/hosts/phoenix-api/` | the HTTP surface — thin adapters over the bot service. |
| `crates/hosts/phoenix-cli/` | the `phoenix bots` command. |

**One new dependency edge in the whole move:** `phoenix-bot → phoenix-skills`.
Everything else is already a dependency, or stays where it is.

---

## Part 0 — Freeze: make the bot concern visible

`phoenix-bot` is `status = "live"` in the manifest, so the gates see nothing wrong.
It is not: four crates declare bot domain types, and the host holds 7 753 lines of
bot logic.

* **A new concern, `bot profile`, owned by `phoenix-bot`.** Its markers are the
  bot's domain vocabulary — `BotProfile`, `BotState`, `BotPatch`, `CapabilityScope`,
  `BotRoutine`, `BotPerformance`, `BotHealthRow`, `KillSwitchState`, `BotInbox`,
  `InboxMessage`, `ProfileRevision`, `ProfileProposal`, `RollbackRequest`,
  `BotSpecialization`, `BotBehaviorMode`, `BotDirectory`.
* **G7 grows** to cover it. Today G7 reports "1 owner" for a concern that four
  crates serve. After this, it reports four, and the baseline records them.
* **A capability matrix** in `crates/OWNERS.toml` — one row per crate that
  touches bots, naming *which* part of the bot it owns:

  | Crate | Owns |
  | --- | --- |
  | `phoenix-bot` | the bot: profile, capabilities, soul, health, performance, inbox, routines, forge, presets, model config, memory scope |
  | `phoenix-core` | the bot vocabulary: `BotState`, `BotProfile`, `BotSpecialization` |
  | `phoenix-agent` | the execution of a bot's plan |
  | `phoenix-storage-surrealdb` | the bot rows, the owner scope, the queries |
  | `phoenix-skills` | the skill library |
  | `phoenix-models` | the model catalog and the router |
  | `phoenix-memory` | the memory service |
  | `phoenix-journal` | the bot work journal |
  | `phoenix-kanban` | the board bots are assigned cards on |
  | `phoenix-proactive` | the proactive signal engine the dispatcher feeds |
  | `phoenix-workforce` | the in-memory roster of *running* workers (not bot profiles) |
  | `phoenix-orchestrator` | staffing goals with bots |
  | `phoenix-api` | the HTTP surface, delegating to `phoenix-bot` |

**Exit:** G7 reports the bot concern with its real owner count; the matrix is in
the manifest; nothing has moved.

---

## Part 1 — One vocabulary for the bot

Five pairs, five owners. Every public name survives; only the *definition* moves.

### 1.1 One `BotState`

`phoenix-core::BotState` is the owner. It already carries the whole state
machine — `parse`, `as_str`, `is_dispatchable`, `is_terminal`, `allowed_targets`,
`can_transition_to`, `transition_to` — and it is already the kernel type the
agent uses. `phoenix-bot` re-exports it, so `phoenix_bot::BotState` keeps working.

Two variants need a home, and neither is a *lifecycle state*:

* **`Paused`** — pausing is a **flag** on the profile (`paused_reason`,
  `paused_at`), not a state: a paused bot is still `active` and can be resumed.
  The host says so in its own comment. The capability lives on in
  `BotProfile.paused` / `paused_at` / `paused_reason`, and `GET /api/bots/{id}/mode`
  keeps returning `"paused"`. **Verified:** the pause feature is unchanged.
* **`Dead`** — a dead bot is a **health fact**, not a lifecycle state. It lives in
  `BotHealthRow.liveness == "dead"` and in `HealthSummary.dead` — which today is
  permanently `0` because it is read from a state that is never written. After
  Part 4 it is computed from the heartbeat. **Verified:** the dead-bot count
  becomes a real number instead of a constant.

`phoenix-bot::BotState::as_str` — dead code today — is kept as a re-export of the
core one, so it still exists.

### 1.2 One `BotRepository`

The storage trait is the owner: it is owner-scoped, it has the queries, and it is
the thing every consumer actually uses. `phoenix-bot::storage::BotRepository` is
**deleted** and `SurrealBotStore` stops being a trait implementation — it becomes
the mapper from `BotRow` to `BotProfile`, which is the only thing it ever really
was. The service takes `Arc<dyn phoenix_storage_surrealdb::BotRepository>`.

*Verified:* the six methods `phoenix-bot`'s trait had all keep working through the
service; the ten it never had become reachable.

### 1.3 One `BotPatch`

The typed one wins: `phoenix_storage_surrealdb::BotPatch` with `phoenix_core::Budget`.
`phoenix-bot::BotPatch` becomes a re-export, so `phoenix_bot::BotPatch` keeps its
name and its JSON shape.

And the bug goes with it: a patch whose budget is not a budget is **rejected**,
not silently treated as unlimited. `Budget` gains `deny_unknown_fields`, so
`{"budget": {"bogus": 1}}` is a `400`, not a bot with no limit.

### 1.4 One kill switch

The **durable** switch is the owner — the `kill_switch:global` row, read through
`get_kill_switch()`. `phoenix-proactive`'s in-process `AtomicBool` becomes a
*mirror* of it: `set_kill_switch` writes the durable row first and updates the
mirror; `kill_switch_engaged` reads the mirror. The bot's fleet health reads the
durable row, so `kill_switch` in the overview is true when it is engaged.

*Verified:* the proactive switch still stops proactive dispatch, and now so does
the bot's own view of it.

### 1.5 One roster, three names that say which

* **Bot profiles** — `phoenix-bot::BotProfile`. Durable. A bot.
* **Worker roster** — `phoenix-workforce::WorkerSpec`. In-memory, ephemeral, the
  set of workers *currently running*. Renamed to `RunningWorker` so nobody reads
  it as a profile.
* **Session roster** — `phoenix-agent-types::AgentRosterEntry`. The daemon's view
  of *sessions*. Already says "agent roster"; the manifest row says "session
  roster" so the two are not confused.

### 1.6 Three "bot mode"s, three names

| Today | Becomes | Where |
| --- | --- | --- |
| `BotBehaviorMode` | `BotFocusMode` | `phoenix-bot::modes` (moved from `phoenix-agent`) |
| `GET /api/bots/{id}/mode` | `GET /api/bots/{id}/state` — **the old path keeps working** as an alias | `phoenix-bot`'s router |
| "bot mode" chat badge | "bot mode" stays in the UI (it is the clearest name for a user), but its API is the *chat agent switch*, which is not a bot route at all | frontend only |

---

## Part 2 — The bot crate owns the bot

The host currently holds the bot's business logic. The bot crate holds a
read-only slice of it. This is the inversion.

### 2.1 The service grows to the whole lifecycle

`phoenix-bot`'s `BotService` today has seven methods. It must have the ones the
host actually implements:

| Capability | Today | Where it lives |
| --- | --- | --- |
| create / list / get / patch | service (read + patch only) | host `create_bot` |
| pause / resume / wake / archive | **missing** | host |
| transition (validated) | **missing** | host `transition_bot` |
| heartbeat | **missing** | host `bot_heartbeat` |
| events | **missing** | host `bot_events` |
| soul revisions | **missing** | host `bot_profile_revisions` |
| soul proposals + review | **missing** | host `create_bot_profile_proposal`, `review_bot_profile_proposal` |
| soul rollback | **missing** | host `rollback_bot_profile` |
| inbox (read / mark read / ack) | **missing** (host has it) | host |
| DM send | **missing** | host |
| templates (export / import) | **missing** | host |
| doctor | **missing** | host |
| routines | **missing** | host |
| model config (get / set / clear / preview) | **missing** | host |
| kill switch | **missing** | host |
| forge | **missing** (only the spec synthesiser is in the crate) | host `auto_forge_bot` |

Every one of these moves into `phoenix-bot`'s service. The host's handlers become
**thin adapters**: parse the request, call the service, serialise the answer. The
host keeps its paths, its status codes and its JSON, so the frontend does not
change.

### 2.2 One HTTP surface

`phoenix-bot` already has a router. The host has 51 routes. There are three
options; the plan picks the second:

1. Keep the host's routes and delete the plugin's — the plugin loses its surface.
2. **Make the plugin's router the implementation and keep the host's paths as
   delegating aliases.** The handlers live once, in `phoenix-bot`. The host's
   `/api/bots/*` keeps working for the frontend; `/api/plugins/phoenix.bot.core/v1`
   serves the same handlers. **No logic lives in two places.**
3. Move the frontend to the plugin's namespace — breaks every existing client.

**Chosen: (2).** The reason it was never chosen before is that the plugin's
namespace is mounted only by the CLI's composition. The host must be able to mount
`phoenix-bot`'s router too — and it already folds plugin routers into the API
(`phoenix-api/src/lib.rs:1614`).

### 2.3 The behaviour moves out of `phoenix-agent`

`phoenix-agent` holds seven private helpers that decide what a bot may do:

| Helper | Decides |
| --- | --- |
| `bot_toolsets` | the toolsets the bot may use |
| `bot_allowed_skills` | the skills the bot may use (and `skills_unrestricted`) |
| `bot_allowed_subagents` | the subagents the bot may spawn |
| `bot_model_overrides` | temperature, max tokens, reasoning effort |
| `bot_thinking_enabled` | whether thinking is on |
| `bot_profile_soul` | the composed soul: profile soul + role focus + preset + focus modes |
| `selected_bot_behavior_modes` | which focus modes the profile selects |

They move to `phoenix-bot::specialization`, and they are **rewritten to compute a
plan rather than to mutate a runner**:

```rust
// phoenix-core::workforce — the value both sides speak
pub struct BotSpecialization {
    pub soul: String,
    pub toolsets: Vec<String>,
    pub allowed_skills: Option<Vec<String>>,
    pub allowed_subagents: Option<Vec<String>>,
    pub model: Option<String>,
    pub model_settings: ModelSettings,
    pub thinking_enabled: Option<bool>,
    pub budget: Budget,
    pub memory_scope: BotMemoryScope,
    pub focus_modes: Vec<String>,
}
```

`phoenix-bot::specialization::plan_for(profile, modes, presets) -> BotSpecialization`
computes it. `phoenix-agent::specialize_for_bot` becomes
`specialize_for_bot(plan: &BotSpecialization)`: it applies the plan to the runner
and nothing else. The agent no longer reads bot metadata, and the bot no longer
knows what a runner is.

**Why the plan lives in `phoenix-core` and not in `phoenix-bot`:** `phoenix-agent`
must consume it, and `phoenix-agent → phoenix-bot` is legal but `phoenix-bot →
phoenix-agent` is not. Putting the *value* in the kernel gives both crates it
without a new edge and without a cycle. `phoenix-core::workforce` already owns
`BotState`, `SwarmState` and `normalize_bot_name` — this is the same home.

### 2.4 The bot's own plugin contributions move

| From | To |
| --- | --- |
| `phoenix-agent::BotDirectory` / `BotDirectoryPlugin` | `phoenix-bot` — a directory is a bot concern. Or deleted: the service *is* the directory. **Decision: delete the type, keep the plugin id** so the host's grant list does not break. |
| `phoenix-agent::bot_modes` (`BotBehaviorMode`, `StaticBotBehaviorMode`, `BotBehaviorModeRegistry`, `BotBehaviorModeRegistryPlugin`, `BotBehaviorModePlugin`) | `phoenix-bot::modes` — renamed `BotFocusMode` etc. |

### 2.5 The dead re-exports go

`phoenix-workforce/src/bots.rs` is four lines of `pub use` from `phoenix-bot`, and
`phoenix-workforce/src/lib.rs` re-exports `phoenix_bot as bot_plugin`,
`BotProfile as FullBotProfile`, `BotService`, `PhoenixBotPlugin`. **Every one of
those has zero consumers.** They are deleted, and `phoenix-workforce` keeps its
own thing: the *running worker* roster.

### 2.6 The `superagent` name collision is resolved

`phoenix-bot/src/superagent/` (a ticket worker loop) and the `phoenix-superagent`
crate (a source/coordinator engine for external work intake) share a name and
share nothing else. The module becomes `phoenix-bot::ticket_worker` — which is
what it is: a worker that takes a kanban card, runs it, and verifies the report.
The crate keeps its name.

---

## Part 3 — The bot has its own memory, skills, models and soul

This is the part the user named, and it is the part that is missing.

### 3.1 Soul — one composition, one owner

Today the soul is composed in `phoenix-agent::bot_profile_soul` from four places:
the profile's `soul`, `phoenix_core::SpecialistRole::instruction()`, the
subagent preset's soul and guidelines, and the focus-mode instructions. The soul
*lifecycle* — revisions, proposals, review, rollback — lives in the host and the
storage layer, while `phoenix-bot`'s own `domain/soul.rs` types are **dead code**.

**After:**
* `phoenix-bot::soul::compose(profile, role, preset, modes) -> String` is the only
  composition.
* `phoenix-bot::soul::Service` owns the lifecycle: revisions, proposals, review,
  rollback. The host's four handlers call it. `phoenix-bot`'s `domain/soul.rs`
  types stop being dead — they become the service's types.
* `RolePreset::default_soul` is **applied** when a bot is created without a soul.
  Today the field exists and is never read, so a bot with no soul has none.
* `phoenix-bot`'s forge advertises "dedicated scoped memory partition" and
  "smoke probe verification" and does neither. Either it does them, or the
  advertised steps change to the ones it really does. **Decision: it does them** —
  Part 3.2 gives it the memory partition, Part 4 gives it the smoke probe.

### 3.2 Memory — the bot's own partition

`memory_scope` stops being a string that says `"workspace"`.

```
BotMemoryScope:
  Workspace          the owner's memory, unchanged            (default)
  Project(id)        the project's memory, unchanged
  Bot                the bot's own private partition          (new)
  BotShared(name)    a named partition shared with other bots (new)
```

* `phoenix-bot::memory::BotMemoryScope` resolves it from the profile's declared
  scope, and `phoenix-bot` **creates** the bot's partition when a bot is forged
  or created with `Bot` scope.
* `phoenix-agent` applies it: `specialize_for_bot` sets the runner's memory scope
  to `bot:<bot_id>` for **writes**, and keeps the owner's scope readable. A bot
  remembers its own work and still sees what the operator knows.
* The scope key becomes `sha256(owner_id, scope_id, root)` where `scope_id` is
  now the **bot** when the bot has its own scope. Today it is always the project.

*Verified:* two bots on the same owner and project no longer share a partition.
A test asserts it: write a memory as bot A, read it as bot B, get nothing; read
it as bot A, get it back.

### 3.3 Skills — the bot's own, resolved against the real library

`phoenix-bot` stores skill *names*. `phoenix-skills` holds the real skills. The
two are never joined.

* `phoenix-bot` gains a `phoenix-skills` dependency (it depends only on `core`
  today, so this is cheap) and resolves every declared skill name against
  `SkillLibrary`.
* An unknown skill is **reported**, not ignored: the capability scope gains
  `unknown_skills: Vec<String>`, and `GET /api/bots/{id}/capabilities` says so.
* `skills_unrestricted` is honoured exactly as `phoenix-agent` honours it today
  (`None` means unrestricted) — the flag moves with the plan.
* The skill *bodies* are loaded by `phoenix-agent` at run time from
  `TaskIdentity.allowed_skills`, which is unchanged.

### 3.4 Models — the bot's own, resolved in one place

The precedence rule is already written down —
`["request", "bot.model_config", "bot.model", "custom_agent", "default"]` — and it
is implemented in the host's `resolve_model_config_envelope`, in `phoenix-agent`'s
`bot_model_overrides`, and in the storage layer's `bot_model_config` table. Three
places.

* `phoenix-bot::models::resolve(profile, config_row, request) -> ResolvedBotModel`
  is the **only** implementation of that rule.
* `phoenix-bot` gains the `BotConfigRepository` dependency it never had, so the
  `bot_model_config` table (primary / fallbacks / counsel / mixture / sampling)
  is inside the bot's ownership instead of outside it.
* `phoenix-agent`'s `bot_model_overrides` is deleted; the plan carries the values.
* The host's `resolve_model_config_envelope` and `bot_model_config` routes call
  `phoenix-bot`.
* The default model is no longer the literal `"nemotron"` that
  `to_domain_bot` invents when the row has none: a bot with no model uses the
  **host's** default model, resolved through `phoenix-models`.

### 3.5 Budget — enforced, not stored

`BotProfile.budget` holds a `Budget`, and `configured_delegation_budget` reads it
into the runner — so the budget *is* enforced today, through the plan. It moves
into the plan unchanged, and `phoenix-bot` gains the ability to **report** spend
(`BotUsage`, which the API already returns as constants) so the budget and the
usage come from the same place.

---

## Part 4 — Truthful surfaces

Every constant in the survey table above becomes a measurement. This is the
difference between a bot panel that says `reputation: gold, 100%` and one that
says what happened.

### 4.1 Performance

`phoenix-bot::get_performance` calls `bot_usage_totals` — the query that exists
and is never called — and reads the bot's runs. `reputation_score`,
`reputation_tier` and `success_rate_percent` are computed from those runs.
`basis` says what the numbers are based on (`"no runs"`, `"verified_runs"`,
`"reported_runs"`), and it is never `"verified_runs"` when nothing was verified.
The host's `bot_performance` route calls the service instead of returning
constants.

### 4.2 Health

`get_health_overview` reads the heartbeats, the durable kill switch and the
states, and computes `stale` (heartbeat older than the threshold), `stalled` (a
lease that expired), `sleeping`, `dead` (no heartbeat and not archived) and
`kill_switch`. `fleet_health_score` stops being `healthy / total` and becomes a
real score. `seconds_since_heartbeat` is computed.

### 4.3 Inbox

`get_inbox` reads the `agent_message` table with the filters it already accepts
and returns real `InboxMessage`s. A database error is an error, not "0 unread".

### 4.4 Capabilities

`requested_capabilities` is what the profile asks for; `effective_capabilities` is
what the host actually granted; `denied_capabilities` and `demoted_capabilities`
are what the host refused. The host's tool policy is the source of truth, so the
service takes it as an input. `memory_scope` is the resolved scope from Part 3.2,
not the constant `"workspace"`. `mcp_servers` is read from the profile's metadata.

### 4.5 The dispatchable rule is one rule

`phoenix-bot` says a bot is dispatchable when its state is `Active`.
`phoenix-agent` says it is dispatchable when the state is active **and**
`paused_reason` is `None`. So a paused bot is reported dispatchable by one and
refused dispatch by the other. The rule becomes: **dispatchable = the core state
machine's `is_dispatchable()` and not paused**. One function, one owner.

### 4.6 The forge tells the truth

`phoenix-bot`'s `ForgeResult` is dead code today: nothing constructs it, and the
host hand-writes a `steps` array that claims
`["spec_synthesis", "duplicate_check", "register_profile", "initialize_memory",
"smoke_test"]` with `smoke_tested: true` while **no memory is initialized and no
smoke test runs**.

* The forge becomes a real service in `phoenix-bot`: `forge(request, actor)` runs
  the steps, returns the `ForgeResult` it already has a type for, and rolls back
  on refusal.
* `initialize_memory` is Part 3.2's partition creation.
* `smoke_test` is a real smoke turn, and its result is the truth.
* The host's `auto_forge_bot` calls it.

### 4.7 The plugin stops lying about itself

* `activate` propagates the `register_service` and `register_tool` errors, the way
  it already propagates the route error. A failed tool registration must fail
  the activation, not leave a healthy plugin with a missing tool.
* `health_check` actually checks the repository instead of returning `Ok(())`.
* The manifest advertises eight capabilities — `bot.profile`, `bot.capabilities`,
  `bot.performance`, `bot.inbox`, `bot.routines`, `bot.health`, `bot.kill_switch`,
  `bot.audit` — and **four of them have no surface at all**. After Parts 2 and 3,
  every advertised capability has a route or a tool. Gate G16 checks it.

### 4.8 The routes stop emitting duplicate keys

`GET /api/bots/{id}/mode` emits `"paused"` and `"paused_reason"` twice, from a
copy-pasted block with a duplicated comment. It also has no `Principal` scoping,
unlike its siblings. Both are fixed; the response shape is unchanged apart from
the duplicate keys.

---

## Part 5 — Reachability

A bot that only exists in a database is not a feature.

### 5.1 The CLI grows a `bots` command

The CLI's slash-command catalogue has `Command { name: "bots", category:
"workforce", summary: "the bot roster" }` — **and no body**. There is no
`phoenix bot` command in the CLI's command enum either.

```
phoenix bots list [--state] [--department] [--limit]
phoenix bots show <id>
phoenix bots health
phoenix bots capabilities <id>
phoenix bots performance <id>
phoenix bots inbox <id>
phoenix bots routines <id>
phoenix bots soul <id>
```

Each prints the same facts the API prints, from the same service, so the CLI is
not a second implementation. The `bots` slash command gets the same body.

### 5.2 The plugin's service and route become reachable

`phoenix.bot.service` is registered and **never resolved by anyone**; the CLI
uses the service object directly. `/api/plugins/phoenix.bot.core/v1` is mounted
and **never called by anyone**. After Part 2.2 both are the real surface.

### 5.3 The frontend gets the bot's state

`GET /api/bots/{id}/mode` has no caller. The Bot detail panel already shows the
profile; it does not show the bot's *state* — active, paused, archived — or its
concurrency limit. The detail view fetches it and shows it. The `bot mode` chat
badge stays: it is the clearest name a user can get for "talk to this bot
instead".

### 5.4 The manifest stops claiming what is not mounted

`phoenix-journal`'s status is `live`, but its **plugin** (`phoenix.journal`) is
never constructed — only its `bot_work_journal` tool is registered, by the API
host. The manifest row becomes `wired` with the reason, or the plugin is mounted.
**Decision: the plugin is mounted** — it is a real plugin with a real service, and
the bot's work journal should be reachable as one.

`phoenix-subagent-control` stays `wired-pending`: it has no bot overlap, and
wiring it is a different plan.

### 5.5 `phoenix-bot`'s public surface is audited

98 public names, 17 with no consumer anywhere. After Parts 1–4, every public
symbol is one of:

* consumed by another crate,
* a route or tool the plugin serves,
* or **removed** — with its feature preserved elsewhere, as the rule requires.

A test in `phoenix-bot` asserts that every `pub` item in the crate appears in at
least one consumer or in the crate's own router/tool surface. That is gate G15.

---

## Part 6 — The gates

| Gate | What it forbids | New? |
| --- | --- | --- |
| G2 | a crate pulling in the storage engine | existing |
| G3 | SurrealQL outside the storage provider | existing |
| G5 | a second SurrealDB version | existing |
| G7 | a concern gaining an owner | **extended** with the bot concern |
| G10 | a crate that does not say what it is | existing |
| G12 | a shared type name nobody has decided about | existing — the bot vocabulary is decided here |
| **G13** | a second crate declaring a bot domain type | **new** |
| **G14** | a bot fact that is a constant where a measurement exists | **new** |
| **G15** | an unreachable public symbol in the bot crate | **new** |
| **G16** | a bot capability the plugin advertises but does not serve | **new** |
| **G17** | the local owner label written as a literal | **new** |

**G13** — the bot vocabulary has one owner. `phoenix-core` owns `BotState`,
`BotProfile` and `BotSpecialization`; `phoenix-bot` owns the rest and
re-exports the core three. No other crate may declare any of the fifteen bot
types. The baseline records today's four offenders — `phoenix-core`,
`phoenix-storage-surrealdb` and `phoenix-agent` — and every collapse lowers it.

**G14** — a bot fact is a measurement. The rule: a bot service method may not
return a constant for a value the store can compute. The gate is a test that
compares the service's output against the repository's, for health, performance,
inbox and capabilities. A bot with no runs reports `basis: "no runs"` and
`success_rate_percent: 0.0` — not `100.0`.

**G15** — no unreachable public symbol in `phoenix-bot`. Every `pub` item is
conserved by a consumer, served by the router or the tool, or gone.

**G16** — no advertised-but-absent capability. Each of the eight capabilities in
the manifest has a route or a tool, or it is not advertised.

---

## The order

| Step | Why here |
| --- | --- |
| 0 freeze | the gates must see the duplication before it moves |
| 1 vocabulary | everything after it compiles against one set of names |
| 2 ownership | the biggest move; do it once the names are settled |
| 3 memory, skills, models, soul | the feature the user named; needs Part 2's service to land |
| 4 truth | the panels start telling the truth |
| 5 reachability | the CLI, the frontend, the manifest |
| 6 gates | the last gate lands once the code it guards is in place |

Each step is independently shippable and reversible. No step deletes a feature;
each step that removes a name first proves the feature is available elsewhere.

---

## What this does not do

* It does not delete a feature. The 51 host routes keep their paths and their
  JSON. The 68 public symbols in `phoenix-bot` are kept, re-exported, or
  replaced by a call that does the same thing.
* It does not merge crates that share a *name* but not a concern. `phoenix-kanban`
  stays the board. `phoenix-proactive` stays the signal engine.
  `phoenix-superagent` stays the external-work coordinator.
* It does not give a bot a private model, or a private deployment. A bot gets its
  own **model configuration**, on the host's models.
* It does not change the plugin-first architecture. `phoenix-bot` gains
  ownership, not authority: it still asks the host for grants and the storage
  layer for rows.
* It does not touch the 45 parked crates. They keep their code and their reasons.
