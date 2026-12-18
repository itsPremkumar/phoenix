# Phoenix bot mode master plan (advanced)

Status: ACTIVE. Related: `PHOENIX_BACKEND_FULL_COVERAGE_PLAN.md` (all subsystems), `PHOENIX_CLOSED_LOOP_SYSTEM_PLAN.md` (loop design), `PHOENIX_SWEEP_FINDINGS.md` (queue), `PHOENIX_LIVE_TEST_RESULTS.md` (ledger), `PHOENIX_UI_LIVE_TEST_PLAN.md` (case inventory + D-rows).

## 1. Goal

Make bot mode the most advanced agent mode Phoenix has: every bot owns its model, skills, memory, sandbox policy, tool grants, learning state and UI surface - each proven by a cross-bot test - while every existing bot feature is verified and every known bot defect is closed.

Definition of done:
- every "per-bot" claim is proven by a test that a second bot cannot see the first bot's data (memory, skills, learning, MCP grants);
- every bot UI surface renders honest, live data (no invented values, no dead controls);
- every BOT-* row in the queue is closed or operator-deferred;
- the bot-mode coverage register has no untested row;
- one bot can be fully configured from the UI alone (create -> model -> skills -> memory -> MCP -> sandbox -> channel -> project -> chat -> learn -> delete).

## 2. What exists today (evidence from this session)

| Area | Per-bot today | Proven? |
|---|---|---|
| Model | `bot.model` + model-config (primary/fallbacks/sampling) | field yes; pinned-model use measured once |
| Skills | `bot.skills` selection | distinct arrays verified |
| Capabilities/toolsets | `bot.capabilities` / `bot.toolsets` | distinct verified |
| Persona | `bot.soul` | yes |
| Thread | canonical chat thread per bot | distinct ids verified |
| Routines / inbox / DM | per-bot routes | yes |
| Subagent preset | `metadata.subagent_preset` | yes |
| Learning ledger | proposals / revisions / rollback per bot id | keyed per bot, isolation unproven |
| Project membership | crew rows | yes (shared projects) |
| Memory scope | `metadata.memory_scope` field | NOT proven - codeword test never completed |
| MCP | global registry | not per-bot |
| Sandbox policy | global config, implied by toolsets | not per-bot |
| Provider credentials | global | not per-bot |
| Channel identity | installation-level adapters | not per-bot |
| Notifications | global preferences | not per-bot |

## 3. Gap analysis versus the latest Hermes Agent (v1.0.7, 2026-12-17)

Hermes's agent mode markets persistent self-written memory, self-authored skills, plugins/MCP, A2A, channels, multi-surface apps and Bot Chat. To be *more* advanced, Phoenix must go past "the feature exists" to "the feature is provably isolated per bot":

1. **Memory** - per-bot scope enforced in every read/write, proven by the cross-bot codeword test, and visible in the UI.
2. **Self-authored skills** - a per-bot skill workspace (authored vs selected), not only a selection from the global catalog.
3. **MCP grants** - per-bot server allowlist; tool composition reflects it.
4. **Sandbox policy** - explicit per-bot filesystem roots, shell allowlist, network policy; enforced by the tools.
5. **Provider/key reference** - optional per-bot key reference (never inline secrets).
6. **Channel identity** - per-bot bindings so a bot answers as itself.
7. **Learning isolation** - same cross-bot proof as memory for proposals/revisions.
8. **Notifications** - per-bot delivery preferences.
9. **Home project** - optional per-bot default workspace.

## 4. Principles

- Plugin-only backend features; the host composes, it does not own feature logic (AGENTS.md).
- One owner per file; one Cargo command at a time; browser only in the lead.
- Per-bot isolation is proven by a negative test (bot B must NOT see bot A's thing), not by a positive one.
- Honest UI: unknown is not 0; a failed read is not empty; no dead controls; no invented status.
- Every fix is RED->GREEN and gated by the lead before commit.

## 5. Implementation plan (phased, with parallel waves)

### Phase 0 - Bot test harness (week 1)
- Two dedicated bots (`bm-alpha-<epoch>`, `bm-beta-<epoch>`) with disjoint model, skills, persona, department; a third bot as the control.
- A codeword protocol: alpha remembers `ALPHA-<epoch>`, beta is asked for it, alpha is asked again - three turns, each verified through the API (not only the UI).
- A bot coverage register generated from the endpoint manifest (`/api/bots**`, 86 routes) plus the UI tabs.

### Phase 1 - Truth and contract fixes (the lying surfaces)
Already largely done in the sweep (BOT-1..22, TRU2-*, CTR4-*): continue closing the remaining rows:
- inbox name-or-id with 404 (done), performance honesty (done), capability ceilings (done), kill-switch engagement time (done), activity projection (off the wire), plugin model-config plan (TRU2 extension), bot groups count contradiction (done), DM schema (done).
- UI: bot card Project action, unread mapping (done), liveness idle classification (done).
Exit: every bot surface shows only what the route sends.

### Phase 2 - Per-bot isolation core (the flagship, parallel waves)

Wave B1 - memory scope (Rust):
- Enforce `memory_scope` on every memory read/write for a bot turn (memory service + tool dispatch): a bot turn reads/writes only its own scope.
- Add `GET /api/bots/{bot}/memory` (facts + items for that scope) and a clear route.
- Tests: cross-bot codeword (alpha knows, beta does not, alpha recalls), scope persisted across reload, operator scope unaffected.
- UI (Wave C1): bot detail "Memory" tab - scope name, latest facts, "clear this bot's memory" with confirm.

Wave B2 - skills workspace:
- Per-bot authored skills directory (e.g. `skills/bots/<bot-id>/`), loaded only for that bot; selected catalog skills remain separate.
- Skills workshop writes go to the current bot's workspace when launched from bot mode.
- Tests: bot A's authored skill never appears for B; disable/remove is scoped.
- UI (Wave C1): "Skills" tab with two sections - Selected from catalog / Authored by this bot - with enable toggles and the missing-on-disk state.

Wave B3 - MCP grants and sandbox policy:
- Per-bot MCP allowlist (metadata or dedicated table), composed into the bot's toolset.
- Per-bot sandbox policy: filesystem roots, shell allowlist, network policy fields, enforced by the tools.
- Tests: a server granted to A is absent for B; a shell command outside A's policy is refused with a typed error.
- UI (Wave C1): "Access" tab - MCP servers (granted/available), sandbox policy editor with the effective values.

Wave B4 - learning isolation:
- Every proposal/revision/memory-learning write carries the bot id and scope guard.
- Tests: A's proposal never appears in B's ledger; rollback only affects A.
- UI: "Learning" tab - timeline of proposals/revisions with state and the applied/rolled-back outcome.

Wave B5 - provider and channel identity:
- Optional per-bot provider key reference (secret reference, never inline) and per-bot channel bindings.
- Tests: two bots bind different channels; a bot without a binding sends nothing.
- UI: "Channels" tab - bound channels with state and unbind.

Wave B6 - notifications and home project (optional):
- Per-bot notification preferences; optional home project with default folder/instructions.

### Phase 3 - Bot-mode UI/UX completion (parallel with Phase 2)
Bot detail tabs become: **Overview** (identity, runtime, at-a-glance), **Chats**, **Work** (tasks, routines, inbox), **Organization** (department, projects, swarms, companies), **Access** (MCP, sandbox, channels, provider), **Memory**, **Skills**, **Learning**, **Settings**.
Rules for every panel: show the source (route or table), render not-reported for absent values, keep failures as failures, no dead controls, every destructive action via ConfirmDialog, every tab a real tablist/tabpanel pair.

### Phase 4 - Full bot-mode feature verification (the complete BM matrix)
For every feature in section 2 of this plan and the BM table in the live-test plan, run the seven-pass protocol: happy -> edit -> destructive -> limits -> realtime -> persistence -> error paths. Each case is PASS / FAIL / BLOCKED with evidence in the ledger.

### Phase 5 - Closed-loop execution
Five hunter varieties rotate over bot mode (contract, truth, lifecycle, realtime, boundary), fixers take the queue, verifiers re-check, the lead gates and commits. The 2-hour automation keeps rounds running.

### Phase 6 - Deploy and ratchet
Commit all bot scopes, regenerate the manifest and docs facts, rebuild `phoenix.exe` once (operator-authorized), restart the gateway, re-run every held live row, then the workspace gates and the unsafe/suppression ratchet.

## 6. Parallel lane allocation (no two lanes on one file)

| Wave | Lanes (max 8 fixers) | Exclusive file groups |
|---|---|---|
| Hunt | 5 hunters | none (read-only) |
| B1 | memory-scope lane | memory service, memory substrate, bot memory route |
| B2 | skills-workspace lane | skills service, skills dirs, bot skills route |
| B3 | access lane | MCP registry, sandbox policy, tool composition |
| B4 | learning lane | bot profile repository, proposals/revisions |
| B5 | identity lane | provider key refs, channel bindings |
| C1 | bot-ui lane (after each B reports) | frontend/src/components/bots/**, bot-detail.ts |
| C2 | chat-shell bot lane | BotDetailPanel, ProjectContextHeader, composer bot chip |
| Verify | verifier | none (read-only) |
| Docs | docs lane | docs/user/**, docs/architecture/** |

Rules: a lane that needs another lane's file stops and reports; Cargo serializes all Rust lanes; frontend lanes run parallel to Rust lanes.

## 7. Verification matrix (every layer per case)

L1 UI exact text/DOM; L2 API read-back; L3 DB read-back after reload; L4 logs (zero new ERROR + the bot events ARE logged: dispatch, admission, reply, scope decisions); L5 disk for authored skills; L6 realtime for live room/board updates. A bot-mode case passes only when all applicable layers agree.

## 8. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Memory scope unproven -> false "isolated" claim | the codeword negative test is the gate; nothing is marked per-bot without it |
| Provider instability / step budget kills multi-turn tests | retry across 3 lanes; raise `max_steps` via operator config (proposed patch) |
| Shared checkout churn | one owner per file, lead gates on a settled tree, commit per scope |
| Rust fixes not live | one authorized rebuild+restart in Phase 6 |
| Over-dispatch | WIP cap 8 fixers, queue the rest |

## 9. Milestones

- M0 harness + register (Phase 0)
- M1 all bot surfaces honest (Phase 1)
- M2 memory isolation proven (B1) - the flagship proof
- M3 skills, access, learning, identity (B2-B5)
- M4 bot UI complete (Phase 3)
- M5 full BM matrix run (Phase 4)
- M6 everything committed, deployed and re-verified (Phase 6); queue empty of S1/S2

## 10. Immediate next actions (this session)

1. Dispatch memory-scope lane (B1) and skills-workspace lane (B2) now - they are the flagship gaps.
2. Queue the bot-ui lane behind them with the tab redesign.
3. Run the codeword test live as soon as the memory-scope lane lands.
