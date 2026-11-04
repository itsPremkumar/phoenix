# Goal-Driven Autopilot — Implementation Plan

Branch: `feature/goal-driven-autopilot` (worktree `.worktrees/feature/goal-driven-autopilot`).

## Problem (what research found)

Phoenix already has every *primitive* for autonomous goal pursuit, but nothing
connects them. Today:

1. **Planning is one-shot and blind** — `POST /api/goals/{id}/plan/generate`
   (`crates/hosts/phoenix-api/src/lib.rs:3027`) runs a single tool-less model call and
   hopes for valid JSON. The planner does not know which tools, models, roles or
   capacity the system actually has. No cycle check happens at write time.
2. **Goals need hand-holding** — plan application returns
   `requires_operator_activation: true`; `claim_next_task` only claims tasks of
   `active` goals; an operator must PATCH the goal to `active`.
3. **Nothing drives the loop** — the APEX `ControlPlane` is an in-memory,
   operator-driven endpoint; `CronScheduler` is dead code; scorecards are judged
   but never consumed; swarm staffing exists but only when an operator starts a
   swarm; failed tasks park forever once attempts are exhausted.
4. **No self-knowledge surface** — the system cannot answer "what can I do, at
   what capacity, right now?" (`GET /api/self/status` covers scorecards only).

## Goal

Once a goal is enrolled, the system drives it to completion on its own:
recon → decompose → staff → activate → supervise → repair/replan → verify →
complete. Bounded, fail-closed, and respectful of the existing scheduler.

## Design principles

- **No second execution loop.** Task execution stays with `TaskScheduler` /
  `AgentRunner::execute_claimed_task` (the `phoenix-orchestrator` lib doc
  explicitly assigns execution ownership to the agent runtime). The engine only
  *feeds and watches* the scheduler.
- **Fail-closed autonomy.** Every loop is bounded (replans, bots, model calls,
  ticks). Kill switch / e-stop pause the engine. Goal content is fenced as
  untrusted data in every prompt.
- **Grounded plans.** Every planning prompt embeds a live capability manifest,
  so plans can only ask for what the system can actually do.
- **Engine-neutral persistence.** Goal, task and plan data go through the
  `TaskRepository` trait (served by either database engine); only the engine's
  own bookkeeping and the workforce operations it drives are Store-coupled,
  per the workforce runtime-family exception recorded above.

## New components

### 1. `[autonomy]` config section — `phoenix-config`

```toml
[autonomy]
enabled = false              # master switch; engine only runs when true
mode = "supervised"          # supervised: staff+activate needs operator | autonomous: full pipeline
tick_seconds = 15            # supervision cadence
max_goals_in_flight = 8
auto_staff = true            # reuse/create bots, start swarm
max_bots_per_goal = 8
allow_web_research = true    # recon turn may use live web tools
allow_replan = true          # strategy rotation on exhausted tasks
max_replans_per_goal = 3
max_repair_tasks_per_replan = 8
stalled_ticks_before_flag = 8
```

`AutonomyConfig` struct with serde defaults, `Config.autonomy` field, section in
`phoenix.toml.example`.

### 2. Durable engine state — `autopilot_goals` table + Store methods

Migration `0071_autopilot_goals.sql` (SQLite) + inherent `Store` methods in
`phoenix-storage/src/autopilot.rs`. Row: `goal_id (PK), owner_id, mode, stage,
recon_notes, attempts, replans, last_event, last_error, enrolled_at,
updated_at`. Stages: `enrolled → recon → planning → planned →
awaiting_activation → staffing → running → done | failed | cancelled` (+
`stalled` flag on running).

Deliberate deviation from the storage rule, recorded here per its own terms:
the engine state lives on the Store alongside the **workforce runtime family**
(swarms, bots, kill switch) the engine drives through the same Store, because
`create_swarm`/`start_swarm` and the SQLite compat runtime are that family's
documented exception. A SurrealDB port of the engine state is tracked as a
follow-up once the workforce family itself ports.

### 3. Capability manifest (self-awareness) — `phoenix-orchestrator::goal_engine::capability`

`CapabilityManifest::collect(config, models, bots_repo)` → JSON + prompt
section covering: enabled tools/toolsets, specialist roles, configured models
(id, provider, context window), orchestrator capacity (max concurrency,
subagents/guardian/collaboration/delegation depth), research reach
(deep-research, web search/extract, browser), memory/letta, storage engine,
workforce (active bots by role, swarm limits, kill-switch state), budget
defaults. Exposed at `GET /api/self/capabilities` and embedded in every
recon/planning prompt.

### 4. Goal engine — `phoenix-orchestrator::goal_engine`

`GoalEngine::new(...)` + `spawn(cancellation) -> Arc<GoalEngine>`; held in
`Extras.autopilot` so routes can talk to it. Dependencies: `Config`,
`Arc<Store>` (workforce ops), `Arc<dyn TaskRepository>`,
`Arc<dyn BotRepository>`, `Arc<dyn ConversationRepository>`,
`Option<Arc<dyn GoalContractRepository>>`, `Arc<AgentRunner>`,
`ModelRouter`, `CancellationToken`.

Intake (`intake.rs`), one goal at a time, bounded:

- **Recon** — one agent turn *with tools* (web search/extract, fs, memory,
  deep-research when enabled) on a dedicated thread. Output parsed into a
  `GoalBrief` (summary, environment facts, constraints, risks, suggested
  roles/strategy). `allow_web_research = false` → prompt says workspace-only.
- **Decompose** — planner turn via `agent.without_tools()`; prompt embeds the
  manifest + brief + goal (fenced untrusted) and demands strict JSON
  (`summary`, `tasks[{key,title,description,role,depends_on,acceptance,
  priority,parent}]`). Lenient parsing (code-fence stripping), then hard
  validation: key uniqueness, dep existence, **Kahn-layering cycle proof**
  (write-time, finally), parent existence + no parent cycles, bounds
  (≤64 tasks), priority range.
- **Persist** — `TaskRow`s (incl. `parent_id` subtasks) + dependency pairs via
  `apply_goal_task_plan`, reusing the version-2 plan JSON shape.
- **Staff** (`staff.rs`) — per required role: reuse active bots (least-loaded
  first), create missing ones (`autopilot-<role>-<n>` souls = role instruction,
  metadata `{source: autopilot}`), respecting `max_bots_per_goal` and bot
  validation rules; then `create_swarm` + `start_swarm` (start does the
  role-match/least-loaded assignment). Best-effort: staffing failures never
  block the goal (unassigned tasks are still claimable by the worker).

Supervision (`supervise.rs`) — pure `decide_actions(observation, policy) ->
Vec<Action>` over the task graph, executed every tick:

- `CompleteGoal` — all tasks terminal, none failed → integrity check
  (`check_goal_integrity` when contracts exist) → `update_goal_state(Completed)`
  → stage `done`.
- `FailGoal` — all tasks terminal, ≥1 failed and no replans left.
- `Repair` — task(s) exhausted attempts: if `allow_replan` and budget left,
  insert repair tasks (bounded) whose description carries the failed task's
  error + result context, with **strategy rotation** (different role, and bot
  model override when alternates exist); re-point dependents of the failed task
  via `replace_task_dependencies`; cancel the dead subtree below it.
- `Stall` — runnable tasks but no worker progress for `stalled_ticks` → flag
  `stalled` with an actionable message (e.g. "enable `[orchestrator]
  enable_subagents`"), keep watching.
- Safety: kill switch active or e-stop → skip tick (stage untouched).

### 5. API — `phoenix-api/src/routes/autopilot.rs`

- `POST /api/autopilot/goals` `{title, description, mode}` — create goal +
  enroll. The one call that hands a goal to the machine.
- `POST /api/autopilot/enroll` `{goal_id, mode}` — enroll an existing
  draft/planning goal with no tasks.
- `DELETE /api/autopilot/goals/{goal_id}` — stop driving (cancel stage).
- `GET /api/autopilot/status` — engine state + per-goal stage table.
- `GET /api/self/capabilities` — the manifest.

`Extras.autopilot: Option<Arc<GoalEngine>>`; routes 503 without it.

### 6. Wiring — `phoenix-cli/src/serve.rs`

When `config.autonomy.enabled`: build a dedicated `AgentRunner` (same
repository chain as the subagent worker), construct `GoalEngine`, spawn it
under the shared `CancellationToken`, publish into `Extras`.

## Out of scope (deliberately)

- Autonomous modification of security posture (tools/permissions are never
  widened by the engine — staffing is metadata + model routing only).
- Consuming scorecards into planning (Phase 2; recorded today).
- APEX lock registry/factory integration (control plane stays operator-driven).
- UI surface (API-first; the workforce panel can render the stage table later).

## Verification

- Unit tests: plan validation (cycles, parents, bounds), planner output
  parsing, staffing selection, `decide_actions` transitions (pure function).
- Storage test: autopilot repository round-trip on SQLite.
- `cargo check -p phoenix-orchestrator -p phoenix-api -p phoenix-cli`
  and `cargo test -p phoenix-orchestrator -p phoenix-storage`.
