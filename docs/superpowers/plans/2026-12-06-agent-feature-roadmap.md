# Phoenix Agent-Feature Roadmap

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** This is a roadmap, not an implementation plan. Promote one wave at a time with `superpowers:writing-plans`, then execute with `superpowers:subagent-driven-development` or `superpowers:executing-plans`. Track progress with the `- [ ]` criteria below; do not start a later wave before the earlier wave's criteria are met.

**Goal:** Close the real gaps between the Phoenix bot surface and the Hermes agent surface - agent configuration, capabilities, automation, models and providers, messaging, safety and access, media, workspace and product, runtime and operations - in five sequenced waves, without deleting a feature, renaming a plugin, route, tool or model, or weakening a test.

**Reference:** the cloned `NousResearch/hermes-agent` source (17 settings sections; `speech/`, `approval/`; 17 plugin families; ~44 skills in 13 categories; `bots/` and `bots/desktop`; `gateway/`; marketplace, library, connections and routines in the desktop nav), compared against this repository on 2026-12-06. Hermes is a reference for capability and shape, never source to copy verbatim.

**Scope:** documentation only. This file changes no code, configuration or migration.

## 1. Goal and non-goals

### Goal

One canonical map of what Phoenix already has, what Hermes has that Phoenix lacks, and in what order the gaps get closed. Every gap row carries a priority, the frontend and backend scope, and its dependencies, so each wave can be promoted to its own implementation plan without re-doing the comparison.

### Non-goals

- **No embedded database.** Phoenix keeps one external SurrealDB server; tests use an isolated namespace or pure logic.
- **No feature deletion or rename.** Existing bots, plugins, routes, tools, models and settings keep working through every wave.
- **No big-bang rewrite.** Each wave ships independently and is reversible.
- **No operator-config edits.** `phoenix.toml`, `.env` and `operator.toml` are read-only to tooling; needed changes are proposed as patches.
- **No secrets in docs, UI or logs.** Provider keys and tokens are displayed only as present/absent.
- **No test weakening.** A failing test is a finding, not an obstacle.
- **Not a substitute for the P0 operational fixes.** The roadmap sequences them, but an imminent security or data-loss finding is fixed immediately rather than waiting for wave 5.

## 2. Current Phoenix inventory

### 2.1 Bot detail surface

`frontend/src/components/bots/BotDetailView.tsx` renders one bot as a read-only survey of independent sections; every section fails alone and absence renders as "not reported", never as zero or empty.

| Section | What it shows today |
|---|---|
| Identity | Name, display name, role, model, department, status, version, epoch and the other profile scalars |
| Soul | `soul` text |
| Capabilities | `capabilities` list |
| Skills & toolsets | `skills` and `toolsets` lists |
| Working now | Current work from the run system (`working` bundle) |
| Performance | Reputation and task statistics |
| Liveness | Heartbeat, last active, status, smoke badge; the smoke probe is an action with its own failure line |
| Projects | Project membership with a link to the Projects view |
| Groups & subgroups | Group rooms with links to Messages |
| Company employment | Department, manager (`reports_to`), responsibilities, succession fallback |
| Board tasks | Kanban tasks for this bot (fleet-wide board behind its own read) |
| Chat history | Canonical thread and recent chat |
| Direct messages | Inbox projection |
| Routines | `BotRoutinesPanel` (create/edit routines) |
| Evolution | `BotEvolutionPanel` |
| Organization position | Org chart position and direct reports |
| Fleet context | Fleet health and peers |
| Organization events | Event stream for this bot |
| Model Config panel | `BotModelConfigPanel` (own read, own failure state) |
| Screen panel | `BotScreenPanel` |
| Profile editor | `BotDetailPanel` modal from `chat-shell/`, which PATCHes the Gateway's profile fields |

### 2.2 Bot profile type

`frontend/src/types/bots.ts` defines the wire contract the surface renders:

- `BotProfile` - `name`, `display_name`, `role`, `soul`, `model`, `toolsets`, `skills`, `avatar`, `status`, `last_active`, `version`, `epoch`, `department`, `reports_to`, `responsibilities`, `capabilities`, `heartbeat`, `succession_fallback`, `reputation_score`, `task_stats`, `routines`, timestamps, roster activity projections (`unread_count`, `last_message_*`) and `smoke`/`alive`.
- `BotTaskStats` - `total_runs`, `completed`, `failed`, `avg_duration_sec`; absent counters stay absent.
- `BotSmokeOutcome` - the last recorded smoke verdict (`status`, `run_id`, `thread_id`, `observed_status`, `answered`, `detail`, `at`).
- `BotTemplate` - the template shape used when creating a bot.
- `FleetHealth` - fleet totals plus measured-only `avg_reputation` and `total_tasks`.
- Helpers: `botDisplayName`, `botRosterLabel` (collision-aware), `collidingBotLabels`, `botInitials`.

### 2.3 Settings shell (wave 1, in flight)

`frontend/src/components/bots/settings/BotSettingsPanel.tsx` is the per-bot settings shell. It groups:

- **Agent:** General, Instructions.
- **Behavior:** Chat, Memory & Context, Voice.
- **Slots:** Tools, Plugins, Providers & Keys, Safety & Approvals.
- **Extensions:** rendered only when a child extension is supplied.

Panels live beside it: `GeneralSettingsForm.tsx`, `InstructionsEditor.tsx`, `ChatSettingsForm.tsx`, `MemoryContextPanel.tsx`, `VoiceSettingsPanel.tsx`, `ToolsSkillsPanel.tsx`, `PluginsPanel.tsx`, `ProvidersKeysPanel.tsx`, `SafetyApprovalsPanel.tsx` and `section-ui.tsx`. The shell reads the GET-all index so it can mark sections the Gateway has not reported, and each panel reads its own section through `useAsyncRead` so an index failure cannot blank a healthy panel.

Backend (in flight): a `bot_settings` table via the append-only migration `0102` plus `GET/PUT /api/bots/{name}/settings/{section}`. At the time of writing `config/migrations/` ends at `0101_task_legacy_defaults.surql`; `0102` must be added as a new file and `0101` must not be touched.

### 2.4 Operational baseline (known P0s)

These are controller-verified against the live deployment and are the reason "operational hardening" is a wave, not an afterthought:

- **API authentication is disabled** - no `api_token` is configured, so API mutations are reachable without a credential.
- **`com.phoenix.agent` has a 72-hour task limit and no restart policy.**
- **The watchdog task is disabled.**
- **Logical backup and restore are not verified on the live endpoint.**

## 3. Gap table per area

Status is `exists` (covered; regression tests only), `partial` (a surface or backend exists but does not yet deliver the Hermes capability) or `missing`. Priority is P0 (security, data loss, liveness), P1 (parity-critical) or P2 (valuable, not blocking). "Hermes reference" names the Hermes section or subsystem being compared.

### 3.1 Agent configuration

Hermes has 17 settings sections: general, instructions, model, chat, memory, voice, tools, skills, plugins, messaging, schedules, safety, browser, providers, workspace, limits, tools-advanced.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| `general`, `instructions`, `chat`, `memory` | `partial` - shell and panels land in wave 1 | P0 | Finish section routing and per-section failure states in `BotSettingsPanel.tsx` | `bot_settings` table (append-only `0102`) and GET/PUT by section | Wave 1 migration and API |
| `model` | `partial` - `BotModelConfigPanel` lives on the detail page, not in settings | P1 | Embed the existing panel as a settings section | Reuse the existing model-config endpoints | Wave 1 shell |
| `providers` | `partial` - `ProvidersKeysPanel` | P1 | Provider order, key presence, never the key | Resolution order and redaction | Wave 2 |
| `tools`, `skills`, `plugins` | `partial` - `ToolsSkillsPanel`, `PluginsPanel` | P1 | Catalogue pickers and enabled sets | Persist and enforce enabled sets | Wave 2 |
| `safety` | `partial` - `SafetyApprovalsPanel` | P0 | Approval mode, guardrails, threat-pattern view | Approval gate and audit | Wave 2 |
| `voice` | `partial` - panel exists but says the voice runtime is not available (`VoiceSettingsPanel.tsx`) | P1 | TTS, transcription and wake-word controls | Voice runtime and provider wiring | Wave 3 |
| `messaging`, `schedules` | `missing` as settings sections | P1 | Two new sections | Gateway and scheduler configuration | Wave 3 |
| `browser`, `workspace`, `limits`, `tools-advanced` | `missing` | P1/P2 | Four new sections | Browser/sandbox settings, workspace roots, limits, advanced tool flags | Waves 2 and 4 |

### 3.2 Capabilities

Hermes: `skills/` (~44 skills in 13 categories), the tools surface, and 17 plugin families including memory, delegation, kanban, context engine, security guidance and web.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Toolsets | `partial` - `BotProfile.toolsets` and `ToolsSkillsPanel` | P1 | Toolset catalogue and per-tool toggles | Tool registry and per-bot enablement | Wave 2 |
| Skills | `partial` - `BotProfile.skills` and the skills list in the panel | P1 | Skill browser by category, enabled set | Skill registry and loading | Wave 2 |
| Plugins | `partial` - `PluginsPanel` with `availablePlugins` | P1 | Plugin catalogue and enabled set | Plugin manifest and activation | Wave 2 |
| Capability scoping | `exists` - `CapabilityScopePanel` | P2 | No new work - regression tests only | No new work | - |
| Hooks | `missing` | P2 | Hook list and status | Hook lifecycle dispatch | Wave 4 |
| Checkpoints | `missing` | P2 | Create, restore, list | Session checkpoint store | Wave 4 |
| Marketplace and library | `missing` | P2 | Browse, install, uninstall | Adapters and manifest validation | Wave 4 |
| Sandbox and computer use | `missing` | P2 | Sandbox status, screen, leases | Sandbox host and lease manager | Wave 4 |

### 3.3 Automation

Hermes: routines in the desktop nav, schedules settings, cron providers, and a `cron_providers` plugin family.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Routines | `exists` - `BotRoutinesPanel` and `BotProfile.routines` | P2 | No new work - regression tests only | No new work | - |
| Kanban board | `exists` - Board tasks section and `fetchKanbanTasks` | P2 | No new work | No new work | - |
| Schedules | `missing` | P1 | Schedule list and editor | Durable scheduler | Wave 3 |
| Cron providers | `missing` | P2 | Cron expression editor | Cron trigger provider | Wave 4 |
| Webhooks | `missing` | P2 | Endpoint and secret management | Signed webhook ingress | Wave 3 |
| Run observability | `partial` - Working now and Performance sections | P1 | Timeline and failure detail | Run events with correlation ids | Wave 2 |

### 3.4 Models and providers

Hermes: the `model` settings section, the `model-providers` plugin family, and per-agent providers settings. Phoenix already owns a large model authority (`config/models.toml`, 8,874 canonical ids) per `2026-12-05-model-config-consolidation.md`.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Model catalogue | `exists` - `config/models.toml` authority | P2 | No new work | No new work | - |
| Model config panel | `exists` - `BotModelConfigPanel` | P2 | No new work | No new work | - |
| Providers and keys | `partial` - `ProvidersKeysPanel` | P1 | Order, presence, redacted display | Key resolution without echo | Wave 2 |
| Fallbacks and per-bot limits | `partial` | P1 | Fallback chain and limit fields | Model policy resolution | Wave 2 |
| Model-provider plugin family | `missing` | P2 | Provider catalogue | One adapter per provider protocol | Wave 4 |
| Usage and cost | `partial` - usage cost migration plus Performance | P1 | Usage and cost rows | Metering per run | Wave 2 |

### 3.5 Messaging

Hermes: `gateway/` (messaging platforms, pairing, webhooks) and the `messaging` settings section; `bots/desktop` handles the DM relay.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Chat history, group rooms, DMs | `exists` - Chat history, Groups & subgroups, Direct messages | P2 | No new work | No new work | - |
| Messaging settings | `missing` | P1 | Platform list and defaults | Configuration store | Wave 3 |
| Gateway platforms | `missing` | P2 | Connection status | Platform adapters | Wave 3 |
| Pairing | `missing` | P2 | Pairing flow | Pairing codes with expiry | Wave 3 |
| Webhooks | `missing` | P2 | Endpoint management | Signature verification | Wave 3 |
| DM relay | `partial` - Direct messages section | P1 | Delivery status | Relay with retry | Wave 3 |

### 3.6 Safety and access

Hermes: `approval/` (gate, smart, yolo, threat patterns) and the `safety` settings section.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| API authentication | `missing` - API authentication is disabled (no `api_token`) | P0 | Token entry and status | Auth middleware on every route | Wave 2 |
| Approval gate | `partial` - `SafetyApprovalsPanel`; backend in flight | P0 | Pending approvals and history | Gate for risky tool calls | Wave 2 |
| Smart and yolo modes | `missing` | P0 | Mode selector with warnings | Policy engine | Wave 2 |
| Threat patterns | `missing` | P0 | Read-only pattern list | Matching and redaction | Wave 2 |
| Guardrails | `partial` | P1 | Guardrail toggles | Enforcement | Wave 2 |
| Secrets handling | `partial` - providers panel | P1 | Present/absent only | Storage and redaction | Wave 2 |
| Audit trail | `partial` | P1 | Audit viewer | Append-only audit events | Wave 2 |

### 3.7 Media

Hermes: `speech/` (synthesis, transcription, voice, wake word), the `image_gen` and `video_gen` plugin families, and browser/computer use.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Speech synthesis, transcription, wake word | `partial` - Voice panel exists; runtime unavailable | P1 | Voice controls | Speech runtime and providers | Wave 3 |
| Image generation | `missing` | P2 | Generate and edit UI | Image provider adapter | Wave 4 |
| Video generation | `missing` | P2 | Generate UI | Video provider adapter | Wave 4 |
| Screen and browser | `partial` - `BotScreenPanel` | P1 | Screen viewer controls | Browser or sandbox session | Waves 2 and 4 |

### 3.8 Workspace and product

Hermes: workspace settings and the marketplace, library, connections and routines entries in the desktop nav.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Projects, groups, company, board | `exists` | P2 | No new work | No new work | - |
| Workspace navigation | `partial` - `lib/workspace-view` | P1 | Keep every view reachable | No new work | - |
| Marketplace | `missing` | P2 | Browse and install | Registry and adapters | Wave 4 |
| Library | `missing` | P2 | Library browser | Artifact store | Wave 4 |
| Connections | `missing` | P2 | Connection manager | OAuth and credential store | Wave 4 |
| Bot templates | `partial` - `BotTemplate` | P2 | Template picker | Template store | Wave 4 |

### 3.9 Runtime and operations

Hermes: `limits` (runtime and limits), `bots/desktop` (sandbox host, VNC filter, placement, leases, thumbnails) and the `schedules` settings section.

| Hermes reference | Phoenix status | Priority | Frontend scope | Backend scope | Dependencies |
|---|---|---|---|---|---|
| Liveness, performance, working now | `exists` | P2 | No new work | No new work | - |
| Task lifetime and restart policy | `missing` - `com.phoenix.agent` has a 72-hour limit and no restart policy | P0 | Policy and status display | Supervisor policy with backoff | Wave 5 |
| Watchdog | `missing` - watchdog task disabled | P0 | Health indicator | Watchdog task and alerting | Wave 5 |
| Backup and restore | `partial` - logical backup/restore not verified on the live endpoint | P0 | Backup status | Verified backup and restore drill | Wave 5 |
| Limits settings | `missing` | P1 | Limits section | Enforcement | Wave 2 |
| Sandbox host, leases, thumbnails, VNC filter | `missing` | P2 | Sandbox and screen panels | Host, lease manager and filters | Wave 4 |
| Fleet context and organization events | `exists` | P2 | No new work | No new work | - |

## 4. Sequenced delivery waves

Each wave is promoted to its own plan. A wave is done only when every criterion is checked with evidence - a command and its result - not by reading the source.

### Wave 1 - Per-bot settings foundation (in flight)

Scope: `bot_settings` persistence, the section API and the settings shell with General, Instructions, Chat, Memory & Context, Voice, Tools, Skills, Plugins, Providers & Keys and Safety & Approvals.

- [ ] Migration `0102` adds `bot_settings` as a new append-only file; `0101` is unchanged.
- [ ] `GET /api/bots/{name}/settings` returns the section index and the stored sections; `GET/PUT /api/bots/{name}/settings/{section}` round-trips every supported section.
- [ ] PUT is version-checked (a stale version is a conflict, never a silent overwrite); an unknown section is 404; a malformed body is 400; no response ever contains a secret value.
- [ ] `BotSettingsPanel.tsx` renders every section above and each panel fails alone (an index failure cannot blank a healthy panel).
- [ ] The frontend unit tests and the API tests pass; no test was weakened to get there.

### Wave 2 - Integration wiring, authentication and approvals

Scope: make the settings real, turn on API authentication, and land the approval backend.

- [ ] Every API mutation requires a credential; unauthenticated requests get 401. Read access is configurable but defaults to authenticated. The token never appears in a log, error body or UI.
- [ ] Risky tool calls pass through an approval gate with smart and yolo modes; threat patterns are matched; every decision is audited with a correlation id.
- [ ] Settings drive runtime behavior: enabled toolsets, skills and plugins; provider order; safety mode and guardrails; per-bot limits.
- [ ] An integration test round-trips settings and approvals on an isolated namespace of the external SurrealDB.
- [ ] No route is renamed and no existing unauthenticated path survives except behind an explicit development configuration.

### Wave 3 - Voice and messaging

Scope: the speech runtime and the messaging surface behind the settings.

- [ ] Voice settings are honored: synthesis, transcription and wake word, each degrading gracefully with a clear "not configured" state.
- [ ] At least one messaging platform works end to end with pairing and signed webhooks.
- [ ] DM relay and group rooms keep working; delivery status and retry are visible.
- [ ] Provider keys and pairing secrets are shown only as present/absent and never echoed.

### Wave 4 - Marketplace, hooks, checkpoints and sandbox

Scope: the extensibility and isolation features.

- [ ] Marketplace install and uninstall go through adapters; existing plugin IDs are unchanged and new ones are additive.
- [ ] Hooks have a defined lifecycle, deterministic ordering and failure isolation.
- [ ] A bot session checkpoint can be created, listed and restored.
- [ ] The sandbox host runs with leases, thumbnails and the VNC filter behind authentication.
- [ ] A retention check proves no plugin, route, tool or model disappeared.

### Wave 5 - Operational hardening

Scope: the remaining P0 operational findings.

- [ ] The 72-hour task limit becomes a configurable limit and `com.phoenix.agent` gets a restart policy with backoff.
- [ ] The watchdog task is enabled and alerts on a stalled or dead agent.
- [ ] Logical backup and restore are rehearsed on the live endpoint and verified by restoring into an isolated database.
- [ ] An auth audit shows no anonymous mutation path.
- [ ] A runbook and a dashboard cover restart, watchdog and restore.

## 5. Rules

These apply to every wave and every promoted plan:

1. **No feature deletion.** A capability may move, be re-implemented or be renamed in the UI, but it never disappears. A retention check is part of every wave.
2. **Plugin IDs, routes, tools and models stay stable.** Existing identifiers are never renamed or reused; new capabilities get new IDs. Model IDs are the authority in `config/models.toml` and are never remapped.
3. **Adapters before deletion.** A replacement ships behind an adapter, is parity-tested against the old path, and only then may the old path be retired - with a documented rollback window.
4. **External SurrealDB only.** No embedded engine (`kv-mem`, `kv-surrealkv`, `embedded-db`) in any manifest, feature flag, test or tool. Tests use an isolated namespace on the real service or pure logic.
5. **Append-only migrations.** New behavior is a new numbered migration in `config/migrations/`; applied migrations are never edited or renumbered.
6. **Never edit `phoenix.toml`, `.env` or `operator.toml`.** Tooling treats them as read-only; any needed change is proposed as a patch for the operator.
7. **Never weaken tests.** A stale test premise is updated to the canonical behavior with the reason recorded; a gate is never deleted or skipped to get green.

## 6. Execution notes

- Hermes counts in this document (17 settings sections, 17 plugin families, ~44 skills, 13 categories) come from the cloned source verified by the controller; re-verify them before a wave's plan depends on an exact number.
- Wave 1 is already in flight; its plan owns `0102`. Later waves must allocate new migration numbers instead of assuming one.
- The P0 operational items are sequenced into waves 2 and 5, but an imminent security or data-loss finding is fixed immediately: sequencing is not permission to leave a live hole open.
- Each wave's plan must include its own verification gate (frontend type-check and tests, Rust tests against the external database, and a runtime probe where the change is observable).
