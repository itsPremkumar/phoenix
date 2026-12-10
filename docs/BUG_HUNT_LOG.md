# Phoenix — Continuous Bug Hunt Log

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Ongoing multi-round bug hunt across frontend, backend, database and runtime.
Each round: parallel specialist agents audit a slice, parent fixes confirmed bugs,
then verify with `cargo check`, `tsc`, and unit tests.

## Round 7 (4 agents: CLI/compat-stubs, A2A/MCP, scheduling/tools, envelope cross-check) — IN PROGRESS

### Found (2 agents reported)
- **A2A/MCP** (17 findings): console A2A register/delegate always 422 (flat body
  vs wrapped/renamed fields); card skills/availability empty; thread rename/
  move/branch/compact no-ops or 422; token usage null; `search_threads` only
  searches first page; `undo_thread` is an intent record not an undo; MCP timeout
  blames arbitrary request; 204 with body. FIXED: A2A register/delegate/bot_card
  envelopes (a2a.rs).
- **CLI/compat-stubs**: 163 `unavailable()` store stubs, ~10 on LIVE paths —
  `/api/tools/permissions`, `/api/channels`, `/api/cognitive/brain`, project
  instructions, execution engines, kanban comments, recipe runs, bot state
  transitions all return errors. No typed repos exist to delegate to for
  tool-permissions/brain — needs new repos+schema (large). Doctor reports wrong
  DB path (legacy `database.url`); tray/service report false success.

### Deferred (large/architectural)
- Compat stubs need typed repos + schema (brain, tool permissions, channels).
- A2A JSON-RPC is a stub; full ACP agent is dead code.
- Thread rename/move/branch/compact/token-usage/search/undo contract fixes.

## Round 6 (3 agents: UI/UX, notifications/voice/settings, goals/brain/proactive) — DONE
Fixed (commit `9b8e84d`): density toggle applies+rehydrates (was a no-op);
proactive status/config envelope normalization + honest "—" metrics; missions
body flattening + `{to}` JSON body; kanban bulk-select/deps/refresh fixes; Bot
Ops poll no longer unmounts forms; create-group double-submit guard; TeamOps
empty-board state; FolderPicker focus trap; brain/proactive error mapping.
Verified: 3107/3107 tests, tsc clean. Deferred: notification sound/master
prefs not read by delivery path; autoplay stale state; goal-integrity keys;
plans/attempts session-only; deliverables has no API.
Round 5: memory consolidation made idempotent (commit `cadcae3`).

## Round 1 (4 agents: backend routes, DB schema, frontend UX, runtime/DB)

### Fixed (commit `64e1e60`)
- **Env-only config**: `Config::load_with_options` now falls back to defaults
  with env overrides when no `phoenix.toml` exists; shared `finalize_env_overrides`.
- **Seed opt-out**: `PHOENIX_DISABLE_DEMO_SEED` now guards messages/kanban/
  company/group/unification auto-seeds (previously only projects honored it).
- **Schema**: `graph_entity_uncertain` edge now writes `similarity`/`at` instead
  of undeclared `score`/`created_at`.
- **Storage error**: `unification_audit` read now `check()`s and propagates
  decode errors instead of returning fake empty audit.
- **Frontend**: newly created project opens its inspector; stable React keys
  on Messages decisions/blockers/events; Projects "Unstaffed" filter.

### Fixed this round (pending commit)
- **Delegation repository injection**: `SurrealRepositories` now owns a typed
  `delegation` repo, wired into `phoenix-api::Extras`, so
  `GET /api/runs/{id}/delegations` no longer always returns empty.

### Confirmed but not yet fixed (tracked)
- Backend: subagents/control response shape (nested `contract.objective` +
  `status`/`parent_agent_id` mirrors); kill-switch paused_bots/paused_count;
  ~12 handlers masking storage errors via `unwrap_or_default` → fake empty;
  swarm task claim/complete are no-ops; forge auto reports unrun smoke test;
  empty PATCH accepted where 422 expected.
- Frontend: run deep-link (`?run=`) not consumed by RunInspectorSection;
  room-run "Start a run" targets nonexistent `/groups/{name}/runs`.
- Runtime: crash-loop detection bypassed on Unhealthy restart path;
  example config leaves fresh install with no DB started.

## Round 4 (4 agents: swarm/team, company/kanban, providers, memory/skills) — APPLIED

### Fixed (pending commit + check)
- **Subagent response shape**: persisted `objective` through the storage layer
  (row struct, repository SQL/schema) and `subagent_json` now emits the nested
  `contract.objective` + `status`/`parent_agent_id`/`subagent_id` mirrors the
  frontend reads (`active` → `running`). `spawn_subagent` reads the objective and
  parent the UI sends. `CreateSubagent` accepts `objective`.
- **Swarm claim/complete no-ops**: these parity routes returned `{"claimed":
  true}`/`{"completed": true}` without writing anything. They now return honest
  `501` pointing to the real `/api/workers/claim` / worker claim flow.
- **`update_subagent`**: state-transition failures now propagate 500, states are
  validated (422 on unknown).
- **More storage masking**: swarm incidents, swarm memory, governor status now
  propagate errors instead of fake empty/false.
- **Collaboration settings**: `update_collaboration` now persists the 11 keys
  into a project domain row and returns them; `get_collaboration` +
  `list_crew` include the `collaboration` object so the settings form loads
  (it previously threw "unreadable collaboration settings block").
- **Company deep link**: `CompanySection` waits for list load and the plugin
  panel no longer acks a core Company OS id it cannot match (was silently
  dropping the request).
- **Providers**: TTS/STT keys now resolve `env:`/`file:` refs; `serde_secret`
  treats `"***"` as empty on round-trip; circuit breaker half-open is now
  single-flight with immediate re-open on failed probe, `is_open()` pure.
- **Notifications/memory/skills**: attention PUT→POST; skill proposals read
  `title`/`rationale`/`state`; recall confidence no longer fabricated; master
  + sound prefs persisted via reserved rows; test-notification GET→POST (GET
  kept as compat alias).

### Tracked, not yet fixed
- Three card stores still disjoint (Company-OS Work / workspace Board / Kanban
  core). Needs a canonical-board migration.
- Swarm plugin cross-swarm message leak (`list_messages` discards swarm_id);
  duplicate-message guard is a stub.
- Consolidation duplicates facts on every run; workspace_ops tool payloads
  drop `tagline`/`autonomy_tier`/`description`; sync_* edge cases.
- OpenRouter cache mutex held across network fetch; frontend hardcoded model
  fallback reintroduces stale models.

## Round 3 — DONE, `cargo check` CHECK_EXIT 0 (0 errors)
All round-3 patches compiled after fixing a double-paren typo in skills.rs
(commit `d1a7a40`). SSE streaming confirmed working (do not change).

## Round 3 history

### Applied (pending commit + check)
- 12 backend handlers no longer mask storage errors with unwrap_or_default:
  subagents list/control, bot events, org chart, bot inbox, skills (4 reads),
  self-status (2 reads), companies (2 reads), brain files. Storage failures
  now surface as 500/503 instead of fake empty data.
- Supervisor: Unhealthy restart path now applies crash-loop detection.
- spawn_supervised: backoff resets after 30s stable runtime; no false restart
  log on clean shutdown.
- phoenix.toml.example: endpoint unset by default (managed sidecar starts DB).
- Vitals watched_path now uses the Surreal data path / workspace root instead
  of the dead SQLite `database.url`.

### SSE investigation CONCLUSION (important — do NOT "fix")
- Streaming is WORKING. The Rust producer emits unnamed `AgentStreamEvent`
  frames, but `main.tsx:15` installs a browser relay (`phoenix/client.ts` →
  `phoenix/rules.ts` → `phoenix/sse.ts translateRunStream`) that translates them
  into the named/id'd LangChain frames the reducer expects. A live browser
  test earlier confirmed text deltas, tool calls and final answer render.
- Changing `stream_message` or `sse-reducer.ts` to "fix" the raw mismatch
  would BREAK the working SPA. Latent gaps: non-SPA HTTP clients see the raw
  format; subagent task panels never get custom events; no Content-Location
  header for pre-first-frame drops; O(n²) text snapshots.

## Round 2 (4 agents: chat/exec, config/security, tests/build, frontend) — DONE

### Fixed (commits `c039761`, `4142dbf`)
- **Security P0**: removed `.` from `workspace_roots` (was exposing `.env`/key
  via workspace-fs API with auth off); `max_auto_risk` privileged→mutating;
  `PathJail` hard deny-list for `.env`, `store.pass`, `*.pem`, `*.key`, `credentials.json`.
- **Delegation repo**: module declared/re-exported, typed repo injected (compile fixed).
- **Tool status wire vocab**: completed/declined/denied/aborted mapped correctly.
- **Stale tests** (15 failures → 0): api-envelope stubs, JSON upload bodies,
  reaction/forward payloads, usage/dashboard route, LiveSubagent.name,
  packagescripts bun→pnpm/tsc. **All 3107 frontend tests pass.**
- **TypeScript**: `tsc --noEmit` clean.

### Confirmed but not fixed (tracked for next rounds)
- Chat SSE: producer emits unnamed frames with no ids while reducer expects named
  LangChain tuples — BUT earlier live browser test showed streaming working, so
  there may be a second path; needs verification before risky changes.
- Reconnect `/runs/{id}/join` returns JSON, client requires SSE.
- Composer delegation/plan-mode options rejected with 501 by run admission.
- Regenerate/edit-resend prepare routes missing.
- Stop may not cancel server run; activeBot stale-switch guard missing.
- Backend: subagents/control shape, kill-switch paused bots, ~12 error-masking
  handlers, swarm claim/complete no-ops, forge auto false smoke.
- Runtime: crash-loop detection bypass on Unhealthy; example config no DB.

### Verification status
- frontend: 3107/3107 tests pass, tsc clean
- backend: `cargo check` running with round-2 fixes (0 errors so far)
- release build: running with all fixes

## Verification status
- `npx tsc --noEmit`: clean
- frontend unit tests: all pass
- `cargo check --workspace`: running (round 1 fixes)
- release build: running with all fixes so far
