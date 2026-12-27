# Phoenix bot mode - advanced improvement and closed-loop bug plan

Status: ACTIVE. Supersedes `PHOENIX_BOT_MODE_MASTER_PLAN.md` where they differ. Companions: `PHOENIX_MASTER_ADVANCED_PLAN.md` (whole system), `PHOENIX_SWEEP_FINDINGS.md` (queue), `PHOENIX_LIVE_TEST_RESULTS.md` (ledger).

## Status update 2026-12-24

Verified state after the 2026-12-21 recon and the Wave 1 lanes; this section supersedes stale status claims below where they conflict.

- **Reconciled queue:** 126 bot-related rows mapped to waves (W1 73, W2 16, W3 28, W4 7, W5 2), with 9 conflicting state claims preserved in `.superpowers/sdd/bot-mode-wave1/queue-reconciled.md` (BOT-1, BOT-9, BOT-12, BOT-20, V-19, V-20, V-25, V-27, TRU2-6; both claims kept, no IDs merged or renumbered).
- **Three S2 rows proven STALE at HEAD, with regression pins added:** MSG-4 (fixed `a728209c` - room SSE; pin at `frontend/tests/render/messages-room-sse.test.tsx`), H3-1 (fixed `27471a55` - swarm restart recovery; 3 regression pins), BOT-2 (fixed `cafe1fa0`/`aef88749` - capability save; pin `capability_save_success_is_not_rendered_as_refusal`).
- **Wave 1 lanes integrated for review:** C (honest hub), F (`bots.ts` honesty - `fetchBots` rejects on failure, `fetchBot` returns null only for 404), E (removed 7 fake-success verbs; `generate-org` pinned as 405), B (persistent learning ledger, migration `0126_bot_learning.surql` after proactive migrations 0124–0125), A (ownership scoping - seven isolated cases added; integrated verification is pending).
- **Design authority:** `docs/superpowers/specs/2026-12-21-bot-mode-advanced-design.md` (main checkout), with per-row disposition in 13.1, verified corrections in 13.2, and decisions D9-D14.
- **Remaining Wave 1 work:** logs-route reconciliation, isolation-suite extension, full gates, endpoint-manifest regeneration, rebase onto `e2b6876b`; live re-verification pending operator authorization.

## 1. Objective

Make bot mode the most capable agent mode in Phoenix:
- every existing bot feature is verified against the real product and enhanced where it is thin;
- every bot owns its model, skills, memory, tool grants, sandbox policy, channels and learning state, each proven by a cross-bot negative test;
- the bot UI exposes every one of those with honest, live data;
- the closed loop keeps hunting and fixing bot defects until the bot section of the queue has no open S1/S2.

Non-goals: redesigning the whole app; changing the tool's core loop; adding anything that bypasses the plugin architecture.

## 2. Ownership model (the per-bot contract)

A bot is an identity with a set of scoped resources. The contract:

| Resource | Keyed by | Rule |
|---|---|---|
| Profile (name, display, role, dept, soul, avatar) | bot id | editable through the fields the PATCH route accepts; the rest is read-only with the reason |
| Model + model-config | bot id | per bot; fallbacks and sampling validated before save |
| Skills | bot id | SELECTED from the catalog + AUTHORED in the bot's workspace; never shared between bots |
| Memory | bot's scope | every variant (`bot`, `project:<id>`, `shared:<name>`) applied; never silently downgraded to `workspace` |
| MCP grants | bot id | a server granted to A is absent for B |
| Sandbox policy | bot id | fs roots, shell allowlist, network policy enforced by the tools |
| Channel bindings | bot id | a bot answers as itself on its bound channels |
| Learning ledger | bot id | proposals/revisions isolated per bot |
| Canonical thread | bot id | each bot's chat is its own |
| Routines / inbox / DM | bot id | per-bot |
| Project membership | project + bot | shared containers; optional home project per bot |

Proof standard: every row above gets a NEGATIVE test - bot B must not see bot A's data - not only a positive one.

## 3. Feature plan by area

Format per area: **current** -> **enhance** -> **new** -> **acceptance** -> **tests** -> **UI**.

### 3.1 Identity & profile
- Current: name, display name, role (normalised to a specialist taxonomy), department, soul/persona, avatar absent, version.
- Enhance: a role picker that shows the taxonomy with a one-line hint per role (no more silent free-text normalisation); display name used everywhere instead of the handle; the persona editor with a template library and a char count.
- New: an identity card that states exactly what the bot owns (scope name, model, skill counts, memory scope) - "what this bot is" in one read.
- Acceptance: editing display name/role/persona persists after reload and shows everywhere; a typed role maps visibly to its canonical value.
- Tests: PATCH each field; reload; a list read reflects it; unknown field refused with the reason.
- UI: Overview tab - identity card + AT A GLANCE tiles.

### 3.2 Runtime (model, budget, concurrency)
- Current: model pin, model-config get/set/clear/preview, budget, max_concurrency, paused state.
- Enhance: the model-config editor validates against known models and refuses credential-shaped keys (done server-side; expose issues in the panel); the resolved plan (primary, fallbacks, sampling, counsel/mixture) is shown as a readable summary, not raw JSON.
- New: per-bot provider key REFERENCE (a secret reference, never an inline secret) with a picker of configured providers; a per-bot budget meter (spent vs cap) read from usage totals.
- Acceptance: a bad model or key is refused with the issue list; clearing a field persists; the meter matches usage rows.
- Tests: preview/put with unknown model -> 422 with issues; clear assignee/estimate; budget meter equals `/usage`.
- UI: Overview runtime card + Settings tab.

### 3.3 Skills (selected + authored)
- Current: `bot.skills` selection; catalog enable/disable; missing-on-disk visible (after the fix).
- Enhance: selection with per-skill description and "why this skill" hint; usage counts per skill; missing skills cannot be enabled.
- New: an AUTHORED workspace per bot (`skills/bots/<bot-id>/`): list, enable/disable, remove, view content; the skills workshop writes into the current bot's workspace in bot mode.
- Acceptance: bot A's authored skill never appears for B; disable is scoped; a deleted authored skill disappears from the catalog for that bot only.
- Tests: cross-bot negative, disable/remove scoped, missing-on-disk reported.
- UI: Skills tab - "Selected from catalog" / "Authored by this bot", each row with state chips and actions.

### 3.4 Memory
- Current: `memory_scope` field; scope variants recorded as fixed at HEAD with lead gate/live proof pending (reconciled queue BI-06); record store, tiers, substrate, facts.
- Enhance: `/api/memory/records?scope=` filters the real scope column; substrate browse defaults to live rows with a total and paging; export/import restores scope, state and relations (or is named a text ingest).
- New: a bot Memory tab - scope name + variant, latest facts with state, item count, recall search, "clear this bot's memory" behind a confirm; a per-bot memory-isolation indicator.
- Acceptance: the codeword test passes both directions (A remembers, B does not know, A recalls); a `project:` scoped bot writes to that project scope; clearing is owner-scoped.
- Tests: the codeword integration test; per-variant scope tests; backup round-trip.
- UI: Memory tab.

### 3.5 Access (MCP, toolsets, sandbox)
- Current: capabilities/toolsets lists; global MCP registry; global sandbox config.
- Enhance: the toolsets editor explains each toolset and shows the effective tool count from the tool registry; capability ceilings are reported honestly.
- New: per-bot MCP grants (allow-list of configured servers); per-bot sandbox policy editor (fs roots, shell allowlist, network policy) with the effective policy shown and enforced; tool preview ("this bot can run these N tools").
- Acceptance: a server granted to A is absent for B; a shell command outside A's policy is refused with a typed error; the effective policy equals the saved one.
- Tests: cross-bot MCP negative, sandbox refusal, effective-policy equality.
- UI: Access tab.

### 3.6 Channels
- Current: global adapters; per-bot chat room membership.
- New: per-bot channel bindings (channel + external identity), bind/unbind, delivery state; the bot answers as itself on its channels.
- Acceptance: two bots bind different channels; unbinding stops delivery.
- Tests: binding round-trip; delivery routed by bot.
- UI: Channels tab.

### 3.7 Learning
- Current: per-bot proposals/revisions/rollback, evolve, soul backfill, skills distill (routes exist; persistent learning ledger landed in Wave 1 Lane B, migration `0126_bot_learning.surql`; owner isolation still needs integrated verification; evaluation write can be silently lost - fixed in the sweep).
- Enhance: the evaluation/promote flow is honest end to end (evaluated state visible, promote refuses un-evaluated with a clear message).
- New: a Learning tab - the bot's proposal/revision timeline with state, the evidence, applied/rolled-back outcome; "what this bot learned" summary.
- Acceptance: A's proposal never appears in B's ledger; rollback only affects A.
- Tests: cross-bot ledger negative; evaluate -> promote; rollback.
- UI: Learning tab.

### 3.8 Chat & threads
- Current: canonical thread, bot-mode chat, attribution defect (bubble labelled Phoenix Assistant).
- Enhance: replies attributed to the bot (author name/avatar) in the transcript and the run record; bot-mode chip shows the pinned bot everywhere.
- New: bot chat quick actions (continue, branch, clear), cross-tab follow for bot threads.
- Acceptance: every bot reply carries the bot id in UI and run record; a reload keeps it.
- Tests: attribution in transcript + run record; cross-tab.
- UI: Chats tab + chat header.

### 3.3 (see above)...
### 3.9 Rooms & collaboration
- Current: room membership, mentions with ACK + real reply, admission.
- Enhance: ACK rows are compact system notices, not messages; exactly one reply per mention under retry/reconnect; a paused bot takes no work and says so.
- New: a room roster panel showing each bot's busy state and its last reply; @role and @everyone resolution preview.
- Acceptance: mention -> one run, one reply; duplicate mention/reconnect -> still one; paused bot -> no run.
- Tests: the admission matrix; second-tab delivery.
- UI: room details.

### 3.10 Delegation & swarms
- Current: subagent preset per bot; managed subagents; batches; swarms.
- Enhance: the preset picker explains each preset's limits; a batch's state is honest (terminal stays terminal, reopen explicit).
- New: per-bot delegation policy (can delegate, max children, budget) and the bot's delegated-work board with disclosed caps.
- Acceptance: a bot cannot exceed its policy; a cancelled batch cannot be resurrected by retry.
- Tests: policy refusal; batch guards.
- UI: Work tab.

### 3.11 Projects
- Current: crew membership, shared rooms, project tabs.
- New (optional): a "home project" per bot with default folder/instructions, without breaking shared projects.
- Acceptance: a bot's home project is used for new work by default; switching is explicit.

### 3.12 Screen & control
- Current: screen read, takeover, handback, escalate (honesty fixed in the sweep).
- Enhance: the screen panel shows the real takeover state with a timestamp and who holds it.
- Acceptance: a failed pause is not reported as escalated; takeover is recorded before it claims active.

### 3.13 Observability
- Current: logs, events, performance, health overview, kill switch, doctor, org chart.
- Enhance: performance numbers are measured or null; health rows classify heartbeats honestly; kill switch lists paused bots with reasons.
- New: a bot "what changed" activity timeline (profile/routines/skills changes with actor and time).

### 3.14 Lifecycle
- Current: create, template, forge/auto, clone, clone-engine, ensure, evolve, smoke, archive, delete (cascading), state, pause/resume.
- Enhance: delete frees the name (agents route), duplicate name -> 409, archive is reversible (unarchive).
- Acceptance: after delete, no crew/room/settings/roster rows remain and the name is reusable.

## 4. UI/UX plan (bot surfaces)

### 4.1 Bot detail page - nine tabs, all real tablist/tabpanel pairs
- Overview: identity card, runtime, AT A GLANCE tiles (TASKS, SUCCESS RATE, LAST ACTIVE, UNREAD - each measured or not-reported), ownership card.
- Chats: canonical thread with attribution, recent messages, open chat.
- Work: routines, inbox/DM, delegated work board (caps disclosed).
- Organization: department, projects, swarms, companies.
- Access: MCP grants, sandbox policy, channels.
- Memory: scope, facts, items, recall, clear.
- Skills: selected + authored.
- Learning: proposal/revision timeline.
- Settings: editable profile fields, locked fields with the reason, model config, subagent preset.

Rules: every panel names its source; absent values say not reported; failures stay failures with a reason and a retry where useful; no control that does nothing; destructive actions behind ConfirmDialog with a pending state; counts equal rows or are marked as a cap.

### 4.2 Bot gallery
Honest health summary from rows, hidden-state disclosure, search/filter over real fields, create/edit entry points, per-card actions that do what they say.

### 4.3 Chat header / composer chip
The pinned bot is visible with its model; switching is explicit; the @ palette separates "tag a bot" from "switch this chat's agent" (already heading-separated) and never lists a bot twice for two reasons.

### 4.4 Bot workspace rail
Only that bot's threads/projects; rename/delete where the API allows, otherwise no affordance.

## 5. Closed-loop bug plan (bot mode)

### 5.1 Hunters (rotate)
Contract (client vs server shapes on bot routes), Truth (invented values, failures as empty), Lifecycle (bot CRUD, by-name vs by-id, cascades), Realtime (bot threads, rooms, board), Boundary (ids, auth, ownership, limits), Isolation (cross-bot negative tests).

### 5.2 The bot test matrix (every feature, seven passes)
Happy path -> edit -> destructive -> limits/permissions -> realtime -> persistence (reload; restart on an isolated instance) -> error paths. Each case: PASS/FAIL/BLOCKED with evidence.

### 5.3 Queue and gates
One queue file, one state machine (`open -> claimed -> fixing -> gated -> verifying -> closed`), lead re-runs every gate, verifier re-checks independently, two failed attempts -> escalate.

### 5.4 Isolation suite (the flagship proof)
For each owned resource (memory, skills, learning, MCP): set it for A -> ask B (must not see) -> ask A (must recall) -> reload -> repeat for the `project:` and `shared:` scope variants.

### 5.5 Exit criteria
No open S1/S2 bot rows; every original FAIL re-run and passed; the isolation suite passes for every resource; the bot UI has no untested tab.

## 6. Parallel lane allocation

| Wave | Lane | Files |
|---|---|---|
| Hunt | 6 hunters | read-only |
| Isolate | memory-scope | memory service, scope, bot memory routes |
| | skills-workspace | skills loading, bot skills routes |
| | access | MCP registry, sandbox policy, tool composition |
| | learning | bot profile repository, proposals |
| | identity | provider key refs, channel bindings |
| | logs | the silent-failure sites |
| UI | bot detail | components/bots/**, bot-detail.ts |
| | chat-shell | BotDetailPanel, ProjectContextHeader, composer chip |
| Verify | verifier | read-only |
| Docs | docs | docs/user, docs/architecture |

Rules: one owner per file; a lane that needs another's file stops and reports; Cargo serializes Rust lanes; browser only for the lead; max 8 fixers.

## 7. Milestones

M0 harness + register; M1 bot surfaces honest; M2 memory isolation for every scope variant; M3 skills workspace + access + learning + identity; M4 nine-tab UI; M5 complete matrix; M6 deploy (rebuild+restart) and live re-verify; M7 queue empty of S1/S2.

## 8. Risks

| Risk | Mitigation |
|---|---|
| Isolation unproven | codeword negative tests gate every "per-bot" claim |
| Provider 502 / step budget | retry 3 lanes, then BLOCKED; operator `max_steps` patch |
| Shared checkout churn | one owner per file, commit per settled scope |
| Stale running binary | one authorized rebuild+restart in M6 |
| Bot UI regressions | full suite + verifier + live tabs |

## 9. Immediate actions

1. Remaining Wave 1 work: logs-route reconciliation, isolation-suite extension, full gates, endpoint-manifest regeneration, rebase onto `e2b6876b` (see Status update 2026-12-24; the earlier memory-scope/skills-workspace "in progress" sequencing is superseded).
2. Next waves per the reconciled queue: W2 enforcement/permissions, then W3 agent depth, W4 surfaces/realtime, W5 closed loop (the learning ledger is no longer "next" - Lane B is complete).
3. Run the codeword isolation test live as soon as M2 lands; live re-verification is pending operator authorization.
