# Autonomous full-surface verification plan (bot mode, projects, messages, kanban)

> Steps use checkbox (`- [ ]`) syntax. This document is a plan, not evidence that a case ran.

**Goal:** Drive real Phoenix prompts and interactions through the browser across bot mode, projects, messages and Kanban; inspect screenshots, logs, API responses and durable records; fix verified defects at their owning layer; and repeat the original and a changed scenario until every in-scope issue has a recorded disposition.

**Run model:** One integrator owns the browser, evidence ledger, defect triage, implementation and final review. Run shared-worktree fixes serially and preserve existing edits. Do not spawn delegated agents unless the user separately authorizes that. Browser actions and agent prompts are the only write path for acceptance cases. API and database checks are read-only evidence.

**Automation stack:** Use the visible browser for the prompt-driven journey and screenshots. Use the existing Playwright fixture for automated repeats and regression coverage: `frontend/tests/e2e/global-setup.mjs` starts the owned verification runtime, while `ui-surfaces.spec.mjs` captures baseline screenshots. The current `five-systems.spec.mjs` is useful supporting coverage, but it performs some edits, moves and deletes through native API calls; those steps do not count as UI-driven acceptance. Add a UI-only prompt suite before claiming full automation. Resolve URLs and database identity from the owned fixture receipt and canonical endpoint configuration; never assume a recorded port or endpoint is still current.

**Two model lanes:** First run the deterministic isolated fixture for repeatable UI, storage and recovery coverage. Then run prompt-quality/tool-use cases through one explicitly authorized sandbox provider configuration. The fixture run does not prove real model quality, and the sandbox run does not replace deterministic regression gates. Do not switch to a paid provider or spend credits as an automatic retry; if the approved sandbox is unavailable or over budget, mark only those cases BLOCKED.

**Authority:** Use `PHOENIX_UI_LIVE_TEST_PLAN.md` for the case inventory and defect IDs, `PHOENIX_PRODUCTION_MASTER_PLAN.md` sections 21–23 for release blockers, integration order and complete product acceptance, and `PHOENIX_LIVE_TEST_RESULTS.md` for sanitized evidence. Root `AGENTS.md` and the Phoenix SurrealDB skill govern all implementation and datastore work.

```mermaid
flowchart LR
    P[Prove isolated fixture] --> U[Drive real browser prompts]
    U --> O[Capture UI, screenshots, run and logs]
    O --> V[Read-only API and isolated DB audit]
    V -->|Pass| R[Repeat changed input and reload]
    V -->|Fail| D[Reuse or open defect ID, fix at owner, run gates]
    D --> U
    V -->|Blocked| B[Record exact prerequisite and continue independent cases]
    R --> C[Scoped cleanup and evidence ledger]
```

## Global Constraints

- External SurrealDB only - never embedded storage, never a mock standing in for the real store.
- Before any write, prove the browser, gateway and database belong to the same isolated verification fixture. Use a real external SurrealDB test namespace/database. If ownership or isolation is uncertain, do read-only inspection only and mark mutation cases BLOCKED.
- Never mutate the shared operator store. Direct API and database access is read-only evidence for UI cases. Do not use a JS or Python database SDK for Phoenix persistence.
- Shared checkout: never overwrite another lane's edits; a fix lane may write only its assigned exclusive paths.
- No commit or push without operator permission; fixes stay as reviewed working-tree diffs unless the operator authorizes a commit.
- No lint suppression, no test weakening, no `unsafe` shortcuts, no editing another lane's files to close a defect.
- A provider outage is retried only within the approved sandbox's documented budget and retry policy; never auto-switch to a paid lane. If it remains unavailable, record BLOCKED and continue with cases that do not need it.
- A case that did not run is BLOCKED, never PASSED.
- Waits are condition-based (text appears, tool pill settles, run state terminal via API), never fixed sleeps for correctness.
- Mutations start from uniquely named artifacts (`<case>-<epoch>`) and are deleted at the end where the UI allows.
- Restart only a gateway and database process owned by the isolated fixture. Never restart, stop or reconfigure the shared service to make a case pass.
- Keep screenshots, traces, logs and fixture receipts under ignored test-output directories; redact credentials, prompt secrets and personal data before adding evidence to a report.
- `phoenix.toml`, `.env`, `operator.toml` are read-only; propose patches instead of editing them.

## Review Focus

Failure modes most likely to bite during this sweep (each gets its test in the owning phase):

1. **Optimistic UI lies** - the toast says saved while the API/DB disagrees (D-21 crew row rejected after `added:true`; D-13 instructions overwritten by description). Test: always read back via API and after reload.
2. **Attribution loss** - bot-produced rows not attributed to the bot (I-14/I-15) or a stored model silently replaced by the default (D-7). Test: run record + transcript author + reload.
3. **ACK without reply** - a mention produces a canned acknowledgement and no real bot run (D-17), and the ACK poisons the reply-admission key (D-19). Test: mention once, twice and after reconnect → exactly one real reply.
4. **Live-sync duplicates or losses** - two tabs, reconnect after restart, board re-renders under live sync. Test: second tab receives each fact exactly once with no reload.
5. **Count disagreement** - member counts vs rows, board tab counts vs cards, project card counts vs crew (D-22 class). Test: exact integer equality from UI and API.
6. **Destructive-op orphans** - deleting a project/bot/card/room leaves threads, rooms or cards behind. Test: API re-check after delete.
7. **Provider failure masquerading as product failure** - 429/502 must be classified as environment; retry only within the approved sandbox budget, then BLOCKED (D-5/D-16).
8. **False database confidence** - an API reread or page reload alone does not prove a durable database write. Verify the canonical stored record through the isolated store's existing Rust-backed/read-only inspection path.
9. **Known unresolved observations** - recheck current register entries instead of assuming fixes are live: D-39 blocked reason persistence; D-32/D-37/D-38 after a current isolated gateway build; bot reply attribution; project description/instructions separation and room provisioning; doubled room prefixes; board SSE through the configured UI path.

## Verification stack (every assertion, all applicable layers)

| Layer | Check |
|---|---|
| L1 UI | exact rendered text, DOM element counts, aria-labels, disabled states via page evaluation |
| L2 API | the same fact re-read from the gateway (`/api/...`), never the UI's own optimistic copy |
| L3 DB | read the canonical record/relations directly through the isolated runtime's existing Rust-backed inspection path or a version-matched read-only SurrealDB query; confirm fixture namespace/database first. A page/API reread alone is not an independent DB check. |
| L4 Logs | compare the run's browser console and owned gateway stdout/stderr/log delta with the preflight baseline; no unexplained new errors, failed writes, retries or secret-bearing lines |
| L5 Disk | file cases: exact path and exact bytes |
| L6 Realtime | a second tab receives the fact with no reload |

A case passes only when every applicable layer agrees. Any disagreement is a defect even when the UI looks right. A successful HTTP response or toast is not proof of stored state.

## Browser automation and screenshot contract

- Use browser controls to reach the real view, type prompts into the actual composer, click the actual dialogs and forms, and observe the rendered result. Do not create or edit acceptance data with `request.post`, direct endpoint calls, seeded production records or database writes.
- For each surface capture an initial state, a populated state, and the result of its primary mutation. Capture empty, loading, validation and failure states when the case inventory exercises them. Save PNGs and Playwright attachments under ignored `frontend/test-results/` output and link each screenshot from the case ledger.
- Run layout captures at desktop and narrow mobile viewports. Inspect overflow, clipping, focus visibility, readable labels, button names, dialog focus/escape behavior, keyboard navigation, empty-state guidance and whether error/retry controls explain the next action. Record objective dimensions and accessibility findings alongside the screenshot; do not mark visual review passed from source inspection.
- The existing `ui-surfaces.spec.mjs` checks a small route set, a visible heading/main landmark, uncaught page errors and screenshots. Extend coverage for the routes and states in Tier 8/Tier 10. The new prompt suite must assert UI outcomes and capture screenshots around each workflow checkpoint.
- A headless Playwright run proves browser automation and repeatability. The visible browser run proves the operator-facing flow. If the visible browser cannot be controlled or viewed, record that visual acceptance as BLOCKED even when headless checks pass.

## Persistence audit contract

For every created or updated fact, record the prompt/action, thread/run ID when applicable, stable record ID, owning project/bot/room ID, exact expected values, API read-back, database read-back, and screenshot. Use the canonical Rust repository and schema/migrations to resolve the record mapping before querying; do not guess table names or treat projected views as the durable owner.

| Surface | Values and links to compare |
|---|---|
| Bot mode | selected bot ID, model, persona/config, thread, user and assistant authorship, run status/model, tool receipts and memory ownership |
| Project | project ID, name, description, instructions, folder, status, crew rows, room link and conversation/thread link |
| Messages | room and project IDs, message ID/body/author/time, mention target, bot run/reply link, member IDs and exact row counts |
| Kanban | canonical card ID, board/project IDs, title, description, status/column, blocked reason, priority, assignee, evidence and status history/revision |

Use distinct values for fields that have distinct controls, then verify each independently after reload. If the canonical contract intentionally aliases fields, document that behavior and make the UI honest; otherwise treat field loss or mirroring as a defect. Check ownership boundaries and orphan rows after deletion. All direct database reads are confined to the isolated test namespace/database; no direct query against the shared live store.

## The autonomous case loop

- [ ] **Step 1: Pick the next case** in phase order and note its id and prompt.
- [ ] **Step 2: Prepare unique artifacts** - fresh conversation or `<case>-<epoch>` entity names.
- [ ] **Step 3: Drive it through the real UI** (typed prompts, real clicks, real dialogs); capture the before and after screenshot.
- [ ] **Step 4: Monitor while it runs** - streaming text, tool pills, run status, browser console, `/api/*` network entries, request/run IDs and owned server log delta.
- [ ] **Step 5: Verify layers L1-L6** (applicable ones), including independent DB read-back in the isolated store, exact field values, relationship counts and screenshot links.
- [ ] **Step 6: Record the verdict** - PASS / FAIL / BLOCKED plus evidence in the ledger.
- [ ] **Step 7: On FAIL, run the defect loop** (below) before moving on for S1/S2; for S3 open the row, defer the fix, continue.
- [ ] **Step 8: On provider outage**, use only the authorized sandbox retry policy; do not switch to paid models. If it remains unavailable, record BLOCKED and continue with fixture-only cases.
- [ ] **Step 9: Continue autonomously** - no per-case questions; the stop conditions below are the only exits.

## The defect loop (per FAIL)

1. Reproduce once; capture evidence: screenshot path, console error slice, `/api/*` request slice, run id, server log slice.
2. File/refresh the `D-<n>` row in the register: case, exact prompt, observed vs expected, severity (S1 blocks the surface, S2 wrong data/behavior, S3 cosmetic).
3. Trace the public caller, owning frontend/plugin/host/storage layer, data contract and failure path; reproduce on the current candidate before editing.
4. Fix one defect at a time in its owning paths. If another editor owns a touched path, preserve it and record the dependency instead of overwriting it. No delegated fix lanes are assumed.
5. Review the diff and run the narrowest relevant gate, then the required crate/workspace gates for touched Rust or frontend paths. DB-backed tests use `powershell/tests/Run-IsolatedDbTests.ps1` only.
6. Rebuild/reload only the isolated runtime; re-run the original prompt, a changed variant and the persistence check. Mark the D-row CLOSED only when all required evidence agrees.
7. Pin a regression: link an automated test that would catch it again, or record why automation is not possible and how the manual check is repeated.
8. If two fix attempts fail, or the defect needs a shared-service restart/config change, leave it open or BLOCKED with evidence and the exact dependency. Do not bypass the gate.

## Decision policy (what the lead does without asking)

| Situation | Action |
|---|---|
| PASS | Record, continue |
| S3 defect | Record it, finish the current case, then fix it before declaring the in-scope sweep complete |
| S1/S2 defect with a clear owner | Fix loop now |
| Provider 429/502 | Retry within the approved sandbox budget; otherwise BLOCKED, continue with fixture-only cases |
| BLOCKED on shared instance (restart needed) | Record, continue with everything else |
| Needs commit/push, operator config, or a shared-instance restart | Keep the change uncommitted; use the isolated fixture or record the exact external approval needed |
| Two failed fix attempts | Stop changing the defect, preserve evidence and report the remaining blocker |

## Phases

### Phase 0 - Harness preflight
- [ ] Confirm branch, HEAD and dirty paths; record the current candidate SHA plus the local diff inventory.
- [ ] Build/use the owned `phoenix-verification` runtime and fresh frontend artifact following `PHOENIX_PRODUCTION_MASTER_PLAN.md` §23.2. Keep the external UI smoke override unset for the isolated fixture.
- [ ] Prove the fixture receipt identifies its own frontend, gateway and external SurrealDB test namespace/database before any write. Do not infer isolation from a healthy endpoint.
- [ ] Gateway health 200 with `database:true`; UI loads with no uncaught page errors or unexplained 4xx/5xx on first paint.
- [ ] Capture baseline screenshots for the four requested views and collect the starting browser-console, network and owned server-log position.
- [ ] One trivial prompt turn completes (proves the model lane); record the lane used.
- [ ] Record baseline counts: `/api/projects`, `/api/bots`, `/api/groups`, board cards, open rooms - so created/deleted artifacts are provable.
- [ ] Open two tabs on the same origin for L6 checks.

**Acceptance:** fixture ownership is proven; baseline and screenshot artifacts are recorded; one prompt turn streams and completes. If any prerequisite fails, do not mutate data; record affected cases as BLOCKED and continue with read-only checks.

### Phase 1 - Bots (Tier 8 section A + Tier 8A "Bot mode (BM)")
- [ ] B-01..B-06 from Tier 8: create, edit settings, palette/room visibility, detail page, delete, bot-mode chat.
- [ ] BM table: bot chip attribution, pinned model in the run record, switching bot mid-thread keeps old authors, bot + project conversation, bot + tools, persona style, `/bot:create`, roster refresh, room mention ACK (D-17), `/bot:delete`.
- [ ] Verify every creation and update on L1+L2+L3: roster UI, `/api/bots`, reload.

**Exit:** every bot case PASS or BLOCKED; every S1/S2 closed; delete leaves no roster/room/crew residue.

### Phase 1A - Per-bot isolation and self-learning

Question: does each bot really own its model, persona, skills, memory and learning state, or do they bleed across bots?

Setup: two dedicated bots (`iso-bot-a-<epoch>`, `iso-bot-b-<epoch>`) created through the UI, each with a distinct model, persona sentence and skill set, plus the existing bots as the control roster. Cleanup deletes both at the end.

| ID | Check | Method | Layers |
|---|---|---|---|
| BI-01 | Model is per-bot | `/api/bots` shows each bot's own `model`; two bots with different models keep them after reload | L1 L2 L3 |
| BI-02 | Pinned model is the one that runs | bot-mode turn on each bot; the run record's model equals that bot's pinned model, not the chat default | L2 L4 |
| BI-03 | Persona is per-bot | same prompt to both bots; each answer follows its own soul/persona, and the other's never | L1 L2 |
| BI-4 | Skills are per-bot | skills listed/removed in one bot's editor do not change the other's (`/api/bots` skills arrays stay distinct), and persist after reload | L1 L2 L3 |
| BI-05 | Capabilities/toolsets are per-bot | declared capabilities/toolsets differ per bot and are enforced per bot | L2 L4 |
| BI-06 | Memory is per-bot | bot A is told a codeword in bot mode; bot B asked for it must not know it; A asked again must recall it | L1 L2 L3 |
| BI-07 | Threads are per-bot | each bot's workspace rail lists only its own threads; A's conversation never appears under B | L1 L2 |
| BI-08 | Memory survives reload/restart | the facts written by each bot are still scoped to it after reload (and restart on an isolated instance) | L3 |
| BI-09 | Self-learning surfaces exist and are per-bot | inventory `evolve`, profile proposals/revisions, skills toggles, memory facts and dreaming for one bot: each either acts on that bot only or is reported as a capability gap | L1 L2 L4 |
| BI-10 | Learning output is attributable | after a bot-mode turn, any new memory/skill/proposal row names the bot that produced it (no anonymous rows) | L2 |
| BI-11 | Cross-bot contamination | search all bots' memory/proposals for the other bot's codeword; a hit is an S1 | L2 L3 |

**Exit:** every isolation check proven per-bot or filed as a defect; the codeword never crosses bots; cleanup removes both test bots and their artifacts.

**Live register (2026-12-17, revision 77a4b87e):**

| ID | Verdict | Evidence |
|---|---|---|
| BI-01 | PASS (API) | two bots created via the UI: `iso-bot-a-d1217a` model `vireonix/auto`, `iso-bot-b-d1217a` model `default-chat`; both distinct in `/api/bots` |
| BI-02 | PARTIAL | bot A's run `run_01a2844c-cb64-7313-a2b5-392789d75b0c` recorded `model: vireonix/auto` (its pinned model) and answered `REMEMBERED`; bot B's turn not run |
| BI-03 | BLOCKED | needs the same prompt sent to both bots in the UI; the browser disconnected mid-session and the `browser` toolset was removed |
| BI-04 | PARTIAL (API) | skills arrays are per-bot (`qa-helper`: task_execution, verification; others: full_stack_delivery, swarm_orchestration, proactive_monitoring); UI skill editing not run |
| BI-05 | PARTIAL (API) | capabilities/toolsets differ per bot (`qa-helper` code.write/task.execute/file_read... vs builder-bot autonomous_coordination.../all_tools...) |
| BI-06 | BLOCKED | the codeword was written to bot A's thread (`thr_01a2844c-bd3f-7428-a46e-d9df0bb0080b`, reply `REMEMBERED`); asking bot B requires bot mode in the UI |
| BI-07 | PASS (API) | each bot has its own canonical thread: A `thr_654e409b-b1cc-574e-871f-712425a3a2ff`, B `thr_72f46d37-174f-57dc-82ec-d9d35fadb210` (`/api/bots/{id}/chat`) |
| BI-08 | BLOCKED | reload/restart needs the UI or an isolated instance |
| BI-09 | NOT RUN | self-learning surfaces exist to inventory by API (`evolve`, profile proposals/revisions, skills toggles, memory); behavior untested this session |
| BI-10 | BLOCKED | needs a bot-mode turn with learning output |
| BI-11 | BLOCKED | needs both bots' memory searchable after BI-06 |

Environment fact: the in-app browser disconnected mid-session and the `browser` namespace was removed from the tool catalog, so every remaining UI-driven case is BLOCKED until it is restored. Probe bots and their threads remain in the store (`iso-bot-*` canonical threads); the bots themselves were deleted by record id after the test.

### Phase 2 - Projects (Tier 8 B + PRJ table + Tier 7 Phase P)
- [ ] Create project with name, description, folder and instructions - verify each field separately after reload (D-13 lesson).
- [ ] Edit settings one field at a time; verify no other field is cleared.
- [ ] Add 2 crew members; verify crew panel, `/api/projects/{id}/members` and presence rows (D-21 lesson: verify the row, not the toast).
- [ ] Room is provisioned at the 2nd crew member and appears in Messages (D-23).
- [ ] Start a conversation in the project; after reload it is still bound (D-26); Conversations tab lists it.
- [ ] Board tab, Messages tab and every detail tab (Overview, Crew & room, Board, Conversations, Memory, Governance, Activity, Work & cost, Autonomy) render real data.
- [ ] Bot workspace rail shows only that bot's projects (D-20 regression).
- [ ] `?project=` deep link restores the project view.
- [ ] Delete project → conversations/room handled per dialog; API re-check shows no orphans.

**Exit:** all project tabs render, no field bleed, no orphans, counts agree between UI and API.

### Phase 3 - Messages (Tier 8 C + MSG table)
- [ ] Rooms list; open a project room; send a message; verify persistence via `/api/groups/{name}/messages`.
- [ ] Second tab receives the message live (L6), exactly once.
- [ ] Unicode and long text round-trip.
- [ ] Members: header count equals rows; add and remove a member.
- [ ] Mention a bot: ACK plus exactly one real reply per mention; repeat the mention and force a reconnect → still exactly one (D-17/D-19).
- [ ] Details tabs (Members/Activity/Polls/Files) render honest states.
- [ ] Room survives a backend restart with reconnect and no duplicates - only on an authorized isolated instance, else BLOCKED.

**Exit:** live delivery proven in two tabs; membership counts agree; no duplicate replies.

### Phase 4 - Kanban (Tier 8 D + K table)
- [ ] Board tab exists with a correct count; create a card via the form → card persists after reload.
- [ ] Create a card via the agent tool in a real project → the same card appears in the UI.
- [ ] Move a card across columns; edit priority/assignee/project/description/evidence; verify after reload.
- [ ] Filter by project; search; delete; verify after reload.
- [ ] Two-tab live sync: a change in tab A appears in tab B (K-07) exactly once.
- [ ] Recurring card and CSV export if the UI offers them.
- [ ] Handshake state on the board is measured (I-11) - record the actual time, fix only if S2.

**Exit:** every card mutation durable; live sync exact; no duplicated cards.

### Phase 5 - Cross-surface matrix (Tier 8 E + X table)
- [ ] Bot added to a project → bot rail, crew panel and room membership agree live (X-01).
- [ ] Room message → notifications/board/activity update as designed (X-02).
- [ ] Everything above survives reload and a backend restart with identical read-back (X-03) - restart only on an isolated instance, else BLOCKED.
- [ ] Console and owned server logs have no unexplained new errors for the whole sweep; classify expected policy denials and environment failures separately (X-04).

### Phase 5A - One linked prompt-driven product journey

Run this after the individual surface cases. Use one unique run suffix across every name and message so the journey can be joined without guessing. Every write below is performed in the visible browser through the UI or a prompt to the selected bot; API/database reads only verify the result.

1. **Bot mode and attribution:** select bot A in the composer and send `Reply with exactly BOTMODE-A-<run-id>. Do not use tools or create data.` Verify the selected-bot chip, exact response, transcript author, thread and run record model/bot ID. Switch to bot B in the same thread; send a different exact marker and verify the first reply keeps its original author/model.
2. **Project setup:** in Projects, create a uniquely named project with different description, instructions and folder values. Add the selected bot(s), verify crew rows and create/open the linked room using the supported UI action. Open a project conversation and verify project scope in its header and run record.
3. **Prompt-created work:** in the project conversation, ask the selected bot to create one Kanban card with a unique title, explicit description, project link and assignee using its enabled board tool. Verify a real tool event, a single card ID and the same card in the project Board tab.
4. **Messages and mention:** send a Unicode marker from the room composer. Confirm the second tab receives it exactly once. Mention one bot with a prompt to reply using a unique marker; verify any system acknowledgement is separate from exactly one substantive bot run and one bot-authored reply.
5. **Board mutation:** open the card in Kanban, edit a field, move it across a column, and exercise the Blocked reason if that status is offered. Verify the changed field and history through reload, API and isolated DB read-back; the reason must be stored, not just retained in a local editor.
6. **Cross-surface retrieval:** ask the bot to report the exact project instruction marker, room message marker and card title/status. Verify each claim against the rendered source and durable record; reject invented or cross-project values.
7. **Reload and second variant:** reload both tabs and reopen the bot thread, project, room and board. Repeat the linked flow with a changed run suffix and changed values. Confirm no duplicate card/message/reply and no data leakage between two bots or projects.
8. **Cleanup:** delete only the uniquely named test artifacts through the UI where available. Verify the intended rows and owned relations are removed while pre-existing records and another owner’s data remain intact.

**Acceptance:** one joined set of UI, run, bot, project, room, message and card IDs is recorded; all expected field values and ownership links agree at UI/API/DB; realtime delivery is exactly once; both original and changed variants pass after reload; cleanup is scoped.

### Phase 5B - Failure, denial and recovery (isolated fixture only)

- [ ] Cancel a streaming bot turn from the UI; verify the visible terminal state, run record and retry affordance, and ensure retry does not create duplicate messages, cards or tool effects.
- [ ] Attempt one action without its required permission; verify a typed denial in the UI/log, no tool execution and no persisted side effect. Use only fixture roles and synthetic data.
- [ ] Exercise one recoverable provider failure through the authorized sandbox adapter, then retry the same prompt within its approved budget; verify the UI distinguishes failure from completion and only one final effect is stored. A scripted model may cover deterministic UI states but cannot pass the real-provider case; if the sandbox cannot safely exercise this path, mark it BLOCKED.
- [ ] Disconnect/reconnect the second tab and restart only the owned gateway fixture; verify message/board streams recover, cursors do not duplicate events, and project/bot/card/message records remain unchanged.
- [ ] If a failure mode or restart cannot be safely induced on the isolated fixture, mark that row BLOCKED with the missing capability; do not simulate success with a mock or stop a shared process.

**Acceptance:** denial creates no side effect; cancellation has an honest terminal state; retries and reconnects converge to one durable effect; restart evidence comes from the owned fixture.

### Phase 6 - Remaining product inventory and convergence

- [ ] Run every still-applicable case in `PHOENIX_UI_LIVE_TEST_PLAN.md` Tier 0–10, including chat basics, tools, project collaboration, delegation/automation, robustness, all four requested surfaces and the Tier 10 UI/UX workstreams. The four-surface plan does not replace the broader product inventory.
- [ ] Reconcile navigation and deep-link views against the current frontend view registry; capture each view and test every interactive state listed in the inventory. Record the exact count discovered and the exact count run.
- [ ] Re-run every originally-FAILed case and its changed variant after fixes; repeat persistence and reload checks.
- [ ] Confirm every in-scope S1/S2/S3 defect is CLOSED with evidence and a regression pin where practical. Reuse existing defect IDs and deduplicate before opening a new one.
- [ ] Append the final ledger summary: discovered/run/passed/failed-then-fixed/blocked counts, defects opened/closed/deferred, exact counts per surface, screenshot links, and command exit codes.
- [ ] Report the stop reason: all scoped surfaces and cases green, or the exact environment/authorization block for each remaining case.

## Fix and integration contract

The integrator owns the defect row and fixes it serially. For each change, record the case ID, exact prompt/action, observed versus expected result, evidence, owner, root cause, files changed, exact gate command and exit code, and residual risks. Preserve unrelated edits. Follow plugin ownership for backend behavior, typed configuration for environment values, the external-store rule for persistence, and the full Rust/frontend gates in `AGENTS.md`. No fix is complete until the original prompt, a changed variant and the relevant persistence check pass on the integrated revision.

## Exit criteria for the whole sweep

- Every applicable case in Phases 1-6 is PASS or BLOCKED-with-reason; every FAIL was fixed and re-run successfully.
- Every in-scope defect in the existing registers is fixed and closed with evidence; an explicit policy/product decision may be documented separately, but a deferred defect means the sweep is not complete.
- UI, API and independent isolated-DB read-back agree on every persisted happy path; console and owned server logs have no unexplained errors.
- Prompt actions were typed through the real browser; screenshots cover each surface and the linked journey; no API write was used to make a UI case pass.
- The ledger records exact counts, ids, paths and commands; no unrun case is counted as passed.
- A final **COMPLETE** status requires zero required cases in BLOCKED or NOT RUN. If an environment or authorization dependency remains, report the sweep as incomplete and list that exact dependency.
- Final summary posted with the stop reason.

## Scale and stopping

The seed inventory is roughly 150+ prompt-driven cases; at 1-3 minutes per real UI turn plus fix loops, the sweep spans multiple long sessions. Phases are independently useful and checkpointed in the ledger, so the sweep can stop between phases and resume from the register without losing evidence.

---

# Full-surface coverage: bot mode, projects, messages, kanban

## Coverage method (how "all features" is proven, not remembered)

Three inventory authorities, intersected, so no feature can be missed by memory:

1. **Live UI**: every view in the workspace registry, every tab on each surface, every control in each panel (read from the rendered DOM, not the source comments).
2. **API manifest**: `qa/endpoint-manifest.json` - every `/api/*` route the surface owns, matched to a case.
3. **Plugin catalog**: the gateway's plugin list - every mounted plugin that contributes routes, tools or UI to the surface.

The result is a **coverage register**: one row per feature/endpoint with `case id | verdict | evidence`. The register lives next to the ledger. A surface is complete only when every row is one of:
- **PASS** - verified on the applicable layers with exact evidence;
- **BLOCKED** - with the exact reason (provider outage, shared instance, missing capability);
- **NOT-APPLICABLE** - with the reason (e.g. an endpoint only used by a non-existent client).

`untested` is never a final state, and a row with no case is a plan gap, not a pass.

## Per-surface sweep order and depth

For each surface, run the same seven passes in this order before moving on:

| Pass | What it proves |
|---|---|
| 1. Happy path | the feature does its advertised job from the UI |
| 2. Edit/update | every editable field round-trips (one field at a time; nothing else cleared) |
| 3. Destructive | delete/archive/remove is complete, dialog-safe, and leaves no orphans |
| 4. Limits and permissions | caps, refusals, read-only paths, typed errors instead of silent no-ops |
| 5. Realtime | a second tab sees each fact exactly once, no reload |
| 6. Persistence | reload, then restart on an isolated instance, read-back identical |
| 7. Error paths | provider down, bad input, malformed id, denied action - each shows a typed, actionable state |

Order: **bots -> projects -> messages -> kanban -> cross-surface**, because projects depend on bots, rooms on both, and the board links every surface.

## Feature checklists (each line becomes one or more register rows)

### Bot mode (BM)
- Selection: `@` palette tag rows, "make this the agent" switch rows, chip, pinned bot, switch mid-thread keeps old authors.
- Identity: name/display_name/role/department/soul/persona, model pinning (per-bot model is the one that runs), capabilities, toolsets, skills (per-bot).
- Isolation: own canonical thread, workspace rail scoped to the bot, memory scope, no bleed of another bot's context or identity.
- Lifecycle: create, edit each field, clone, evolve, smoke, archive, delete (+ crew/room cascade), profile proposals/revisions.
- Runtime: routines, inbox, presence/working state, subagent preset, settings panels, logs, screen, groups/companies/projects the bot belongs to.
- Chat: bot-mode turn completes, reply attributed to the bot, run record carries the bot id and model, failure shows a typed error.
- Rooms: bot as member, mention -> ACK + exactly one real reply, duplicate mention/reconnect still one, paused bot takes no work.

### Projects (PRJ)
- Create: name, description, instructions, folder, company, constitution/presentation JSON, template - each field verified separately after reload.
- Settings: edit every field one at a time; no other field cleared.
- Crew: add/remove, roles, presence rows, counts agree with the API.
- Room: provisioned at 2 members or via Room, appears in Messages, members mirror crew.
- Conversations: start, move into the project, durable after reload, listed across pages.
- Tabs: Overview, Crew, Work, Messages, Memory, Governance, Activity, Work & cost, Autonomy, Board - each renders real data, never a blank or "unreadable".
- List: counts, filters (team crews / single agent / unstaffed), scope filter, deep link `?project=`.
- Delete: conversations/rooms handled per dialog, no orphans in API or DB.
- Bot rail: shows only that bot's projects.

### Messages (MSG)
- Rooms: list, open, project rooms, bot rooms, direct chats, create/join, rename if offered, archive.
- Send: text, unicode, long text, multiline, attachments/files, edit, delete, forward, reply threading, reactions.
- Mentions: ACK, real dispatch, admission (one reply per mention), role/everyone tags, preview strip.
- Members: count = rows, add, remove, roster agreement with the project crew.
- Details: Members/Activity/Polls/Files tabs render honest states (never an invented value).
- Realtime: second tab receives each message once; reconnect after restart has no duplicates.
- Notifications: unread count, bell panel, mark-read.
- Failures: unreadable room, zero-member room, missing group - typed errors, never a silent loop.

### Kanban (K)
- Boards: default + per project, scope switch, counts live, handshake state measured.
- Cards: create via form, create via agent tool (same card in UI), edit every field, move stage via arrows AND via the dialog, priority, assignee, project, company, description, evidence, dependencies, estimate, blocked reason, progress, deadline, time tracking, comments.
- Lifecycle: delete, duplicate, recurring, CSV export.
- Views: search, filters (agent/company/project/priority), swimlanes, WIP limits, metrics history, bulk operations.
- Realtime: two-tab sync exactly once; reload persistence; restart persistence on an isolated instance.
- Failures: rejected move restores the previous stage with a typed error; no dead controls.

### Cross-surface (X)
- Bot added to project -> rail, crew, room agree live.
- Room message -> notification/activity as designed.
- Card <-> project board tab <-> bucket counts agree.
- Restart persistence of every fact created in the sweep.
- Console zero errors and server log zero new ERROR lines for the whole sweep.

## Bug disposition (every FAIL)

1. File `D-<n>` with severity (S1 blocks the surface, S2 wrong data/behavior, S3 cosmetic).
2. One fix subagent per defect, exclusive write paths, gates in the report.
3. Lead reviews the diff, runs the narrowest gate, re-runs the original prompt plus a changed variant.
4. Regression pin: a unit/Rust test that would catch it again, or an explicit "no test possible: reason".
5. S1/S2 must close before the surface is green; S3 is fixed after the surface is green or deferred with a reason.
6. A defect that cannot be fixed in-session stays open in the register with its evidence - never silently dropped.

## Definition of done for this plan

- The coverage register has no `untested` rows for the four surfaces.
- Every S1/S2 defect is closed or explicitly deferred by the operator with a reason.
- Every originally failing case was re-run and passed (or is BLOCKED with a reason).
- The ledger records exact counts, ids, paths, commands and exit codes.
- The final summary lists cases run/passed/fixed/blocked and defects opened/closed/deferred per surface.

---

# Closed-loop operating protocol (advanced setup)

One round = one full loop. Rounds repeat until the definition of done is met.

```
HUNT ──> FILE ──> TRIAGE ──> FIX ──> GATE ──> VERIFY ──> CLOSE / REGRESS ──> next round
  ▲                                                                          │
  └────────────────────────────--  (regressions reopen rows) ────────────────┘
```

| Stage | Owner | Output |
|---|---|---|
| HUNT | hunter lanes (read-only, one per surface) + the lead's live browser sweep | findings with evidence (endpoint or file:line, observed vs expected, repro) |
| FILE | lead | one row in `PHOENIX_SWEEP_FINDINGS.md` (`BOT-`, `PRJ-`, `MSG-`, `KAN-`, `UX-`) or a `D-<n>` in the live-test register, with severity |
| TRIAGE | lead | severity confirmed by effect, duplicate merged, owner path identified |
| FIX | one fix lane per defect group, exclusive paths | diff + RED->GREEN test + gate report |
| GATE | lead (never the lane alone) | narrowest gate re-run: typecheck+unit, or cargo check + isolated-DB test |
| VERIFY | lead in the real browser (frontend) / gated tests (backend until a restart is authorized) | original prompt + a changed variant re-run |
| CLOSE | lead | row marked fixed with evidence, or REGRESS back to FIX (max 2 attempts, then escalate) |

## WIP and resource locks

- At most one Cargo command at a time across all lanes (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`).
- The isolated SurrealDB test store serves one run at a time (`Run-IsolatedDbTests.ps1`).
- The in-app browser belongs to the lead only.
- One owner per file: a lane's exclusive paths may not be edited by another lane until it reports. The ownership map is in `PHOENIX_SWEEP_FINDINGS.md`.
- Max 8 concurrent lanes; a ninth request waits for a report.

## Severity gates

- S1 (surface unusable / data loss): fix immediately, before anything else.
- S2 (wrong data, silent loss, lying UI): fix in the round; the surface is not green until closed.
- S3 (cosmetic/papercut): batch after the surface's S2s are green, or defer with a reason.

## Rules of the loop

- A case that did not run is BLOCKED, never PASSED.
- A provider outage is retried across up to 3 lanes, then BLOCKED - never FAIL, never PASS.
- No fix merges blind: the lead reviews every diff and re-runs the gate.
- No suppression, no weakened tests, no embedded DB, no commit/push without the operator.
- Two failed fix attempts on one defect -> escalate with both reports; keep the row open.
- Every closed row carries a regression pin (test) or an explicit "no test possible: reason".

## Unattended rounds

The loop can also run scheduled rounds through OpenCode's automation tools (a cron job that re-runs a hunt round). That spends model budget without an operator watching, so it is NOT enabled by default: enable it only with an explicit interval, a lane cap and a budget decision from the operator.

## Hunter swarm and the shared queue (enhanced model)

Goal: five different hunter varieties keep hunting on a rolling cadence, every finding lands in ONE common file, and a pool of fixer agents takes rows from that file, updates them with details, and completes them.

### The five hunter varieties (each round rotates 2-3 of them)

| Hunter | Looks for | Typical evidence |
|---|---|---|
| Contract | request/response shape vs what the client reads (envelopes, field names, aliases, types) | endpoint + client file:line |
| Truth | dishonest values: invented defaults, empty-on-error, optimistic UI, "not reported" shown as 0 or ok | endpoint + observed vs expected |
| Lifecycle | CRUD round-trips, by-name vs by-id, delete/archive orphans, idempotency, stale state | repro command |
| Realtime | SSE/WS streams, two-tab sync, reconnect, duplicates, polling vs push | frame/HTTP slice |
| Boundary | malformed ids, unknown handles, permissions, limits, oversized input, injection | repro command |

### The single common file: the queue

`PHOENIX_SWEEP_FINDINGS.md` is the one queue. The inventory tables hold existence and ownership; a row's STATE lives in the "Queue state" table at the bottom, one line per changed row:

`ID | state | claimed by | attempt | details | verify-evidence | updated`

States: `open -> claimed -> fixing -> gated -> verifying -> closed` (or `regressed` back to `fixing`, `escalated` after two failed attempts, `blocked` with a reason, `deferred` by the operator, `dup-of <ID>`). Absence of a row means `open`.

### Write serialization (why hunters do not edit the file)

Five agents appending to one file at the same time lose updates (read-modify-write races). Ruling: hunters are READ-ONLY and return their report; the queue owner (the lead, or the round's queue-writer agent) is the only writer of the common file. Fixers update their own state line through the same owner. This keeps ONE file and exactly one writer - the file stays the single source of truth.

### Fixer pool

- A fixer claims the highest-severity `open` row with a clear owner, sets `claimed`, and takes exclusive write paths.
- It fixes, gates, and updates the line with the diff summary and gate exit codes (`gated`).
- The verifier (a different agent, never the fixer) re-runs the original prompt and a changed variant, then sets `closed` with evidence, or `regressed` with the failure.
- Two failed attempts -> `escalated` with both reports; the row stays visible.

### WIP and resources (unchanged)

Max 8 fixer lanes, one Cargo command at a time, one isolated-DB run, browser only in the lead, one owner per file. Hunters are read-only and do not consume write locks.

### Cadence

In-session rounds run while the operator is present; the overlapping 12h automation (`aut_2849ed78...`, overlap-guarded, expires 2027-01-16) keeps rounds running unattended. Each round: preflight -> hunt (rotating varieties) -> file -> claim -> fix -> gate -> verify -> close -> ledger.

## Planned gates and artifacts

These commands are planned; no gate is passed merely because it appears here. Use the isolated fixture procedure in production plan §23.2, capture every command's exit code, and assert the discovered test count is nonzero.

1. From `frontend`, run `bun run verify` for typecheck, unit suites, branding, extra tests and distribution freshness.
2. Run `bun run test:e2e --list`, assert the discovered count is nonzero, then run `bun run test:e2e` against the owned isolated runtime. The UI-only prompt suite must be included in this run.
3. For Rust changes, set `CARGO_TARGET_DIR=C:\phx-t`, serialize Cargo commands and run one command at a time with `-j 1`:

   ```powershell
   $env:CARGO_TARGET_DIR = 'C:\phx-t'
   cargo check --workspace --all-targets -j 1
   cargo rustc --workspace --all-targets -j 1 -- -D warnings
   cargo clippy --workspace --all-targets -j 1 -- -D warnings
   $env:RUSTDOCFLAGS = '-D warnings'
   cargo doc --workspace --no-deps -j 1
   cargo check -p phoenix-cli --no-default-features -j 1
   ```

   Run relevant `cargo test` commands through `powershell/tests/Run-IsolatedDbTests.ps1`. Report each exact command, feature set/target, exit code and actual test counts.
4. Store screenshots and browser/network/log extracts under ignored test-result paths. Put sanitized evidence, candidate SHA, local-change note, case IDs, expected/observed values, commands, exit codes, counts and blocked reasons in `PHOENIX_LIVE_TEST_RESULTS.md`. Update `PHOENIX_UI_LIVE_TEST_PLAN.md` with defect IDs and closure evidence; do not overwrite another lane's entries.

## Readiness snapshot for this plan review

Reviewed on 2026-12-17 at branch `main`, HEAD `77a4b87ea6c8320e4481f475232b5ecbac7585f9`, with existing local changes across the UI plan/results and implementation paths. The previous handoff is dated 2026-12-16 at `4e050074`, so its live environment observations are stale relative to this checkout. A `phoenix.exe service run` process was present from `C:\phx-t`; no Vite/Bun development server was present in the process inventory. Health endpoints were not probed and no prompt, DB mutation, build or test was run while authoring this plan. Start with the owned verification fixture; do not use the already-running service as the test target.
