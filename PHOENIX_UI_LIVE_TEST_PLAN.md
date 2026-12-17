# Phoenix UI live test plan (prompt-driven, real browser)

Status: ACTIVE. Owner: this session. Evidence ledger: `PHOENIX_LIVE_TEST_RESULTS.md`.
Last revision tested: recorded per case at run time (`git rev-parse --short HEAD` + local diff).

## Intent

Prove that a single operator, using only the real web UI in a real browser, can drive
Phoenix through every user-facing capability - from "hi" up to projects, tools,
delegation, swarms and real-time messaging - and fix every defect found, in one
closed loop: prompt -> observe -> verify -> (fail: reproduce, fix, re-deploy) -> re-run.

No mocks. No direct API calls standing in for the UI. The agent sends the prompt
through the browser, watches the UI, browser console, network traffic, the Vite
proxy log and the Phoenix backend, and checks the final answer/artifact itself.

## Environment (historical run snapshot; reverify before each run)

| Piece | Value |
|---|---|
| Repo | `C:\Users\PREM KUMAR\Videos\phoenix`, branch `main` |
| Backend | `phoenix serve` on `127.0.0.1:8181` (`/api/health` ok, database connected) |
| Frontend | Vite dev server `127.0.0.1:3000`, proxies `/api` -> 8181 |
| Database | external SurrealDB `ws://127.0.0.1:8000` |
| Browser | in-app Chromium via browser tools (explicit `tabID` on every action) |
| Logs | browser console + network (`/api/*`), Vite log, backend output |

These values describe a prior run, not current service health or permission to test that endpoint.
Before every run, inspect the current branch/revision, processes, build and fixture receipt. All
mutating cases use an owned isolated runtime and external test database.

Rules honored: shared checkout - never overwrite other lanes' edits; no commit/push
without permission; no embedded DB; no lint suppression or test weakening to make a
case pass; a case that did not run is BLOCKED, never PASSED.

## The loop (per case)

1. **Send** the prompt through the composer in the browser (typed, not an API call).
2. **Watch** while it runs: streaming text, tool pills, status, browser console,
   `/api/*` requests in the network panel, Vite proxy errors, backend errors.
3. **Verify** the final output independently: the answer content, the artifact on
   disk, the record in the inspector/sidebar, or the state after reload.
4. **Record** PASS / FAIL / BLOCKED with evidence (screenshot or text, request
   status codes, exact counts).
5. **On FAIL**: reproduce once, read the console/network/backend error, locate the
   owning component, fix at the cause, run the narrowest gate (frontend
   `typecheck`/unit test, or `cargo check -p <crate>` in the shared Cargo slot),
   reload/redeploy, re-run the same prompt, then a slightly changed prompt.
6. Update `PHOENIX_LIVE_TEST_RESULTS.md` with the row and actual counts.

## Ordered case list (easy -> hard)

Each case: `ID - prompt - expected - verified by`.

### Tier 0 - preflight (no prompt)
- **U-00** Backend health: `GET /api/health` 200, `database:true`; `/api/ops/status` 200.
- **U-01** UI loads at `127.0.0.1:3000`: shell renders (sidebar, composer, inspector), zero console errors, zero 4xx/5xx on first-paint `/api/*` calls.
- **U-02** Reload keeps state (conversation list re-renders from the API, no blank screen).
- **U-02a** Stale thread pointer: restore a thread id that no longer exists -> UI recovers gracefully, no repeated 404 console spam.
- **U-03** Layout sanity at narrow and wide viewport (no overflow/clipped composer).

### Tier 1 - chat basics
- **U-10** `hi` -> streamed reply, completes, no error bubble; network shows one turn request 200 (SSE).
- **U-11** Multi-turn context: `My name is Testy.` then `What is my name?` -> answers Testy.
- **U-12** New conversation (+ New Conversation): appears in sidebar, empty composer, old thread intact.
- **U-13** Conversation search: type part of the U-10 title -> filters to it; clear -> full list.
- **U-14** Multiline + Shift+Enter: two-line prompt arrives as one message.
- **U-15** Markdown: ask for a code block, a table and a list -> all render (not raw text).
- **U-16** Long answer renders without breaking the transcript (scroll, no clipped content).
- **U-17** Stop/cancel mid-stream -> run stops, partial text kept, UI returns to idle, no orphan spinner.
- **U-18** Rename conversation + reload -> title persists.
- **U-19** Delete/archive conversation -> disappears from sidebar, does not 500.
- **U-20** Reload after a completed turn -> transcript and tool pills still there (persistence).
- **U-21** Empty input and whitespace-only input -> send is a no-op, no 400 spam.
- **U-22** Slash command (`/` opens palette, run one harmless command) -> works.
- **U-23** @ mention an agent in the composer -> mention chip resolves, sends.
- **U-24** Enter sends / Shift+Enter newline (keyboard contract).
- **U-25** Failed run feedback: force a provider failure -> the transcript shows an error with a retry affordance, never a silent dead turn.
- **U-26** Model selection: pick a non-default model, reload -> the choice persists; new conversation uses it.
- **U-27** Interrupted run evidence: a run cut off after tool calls keeps its tool pills and offers Try again.

### Tier 2 - single tools (each prompt must actually invoke the tool)
- **U-30** Web search: `Search the web for the current SurrealDB stable version and cite the source.` -> search tool pill, real result, citation opens.
- **U-31** URL fetch: `Open https://example.com and summarize it.` -> fetch tool, summary matches page.
- **U-32** File read: `Read README.md and list its top-level headings.` -> read tool, headings match file.
- **U-33** Folder creation: `Create a folder sandbox/u33/ inside the workspace.` -> directory exists on disk.
- **U-34** File creation: `Create sandbox/u33/hello.txt containing "phoenix-ok".` -> file exists with exact content.
- **U-35** File edit: `Append a second line "line-2" to sandbox/u33/hello.txt.` -> diff correct, no truncation.
- **U-36** Shell: `Run git status --short and show me the output.` -> command pill, output matches.
- **U-37** Code mode: `Use code mode to compute the 10th Fibonacci number and return it.` -> code tool, answer 55.
- **U-38** Glob/grep: `Find every *.toml file under config/ and list them.` -> matches disk.
- **U-39** Memory write/read: `Remember: my project codeword is ORCHID.` -> new conversation `What is my project codeword?` -> ORCHID.
- **U-40** Tool approval gate: trigger a write-class tool -> confirmation card shown, approve works, deny works.
- **U-41** Tool failure path: `Fetch https://this-host-does-not-exist.invalid` -> clean typed error in UI, turn continues, no crash.
- **U-42** Parallel tool use: `Search X and read README.md at the same time.` -> both run, both results used.
- **U-43** Shell tool availability: ask which tools are available; a missing `shell`/process tool is recorded as a capability gap, not a model whim.
- **U-44** Database round-trip: create a thread + message in the UI, read it back via `/api/threads` and after reload -> same ids and content (frontend->backend->DB).

### Tier 3 - projects and workspace
- **U-50** Create project (New Project dialog) -> appears in Projects, dropdown lists it.
- **U-51** New conversation inside the project -> breadcrumb shows project, sidebar nests it.
- **U-52** Inspector Files tab shows the project files (incl. U-33/U-34 artifacts after attach).
- **U-53** Inspector Tasks tab: ask the agent to create a task -> task appears, status updates.
- **U-54** Inspector Knowledge tab: add knowledge, ask a question that needs it -> answer uses it.
- **U-55** File upload from the composer paperclip -> message shows the attachment, agent reads it.
- **U-56** Project switch + back -> previous thread restored, no bleed between projects.
- **U-57** Delete project -> conversations handled per dialog, no orphan 500.
- **U-58** Workspace vitals / system monitor section loads real numbers (no NaN, no infinite spinner).

### Tier 4 - agent, delegation, automation
- **U-60** Subagent: `Delegate a short research task to a subagent and summarize its result.` -> child run visible, result merged.
- **U-61** Swarm mode: enable swarm, run a small task -> board shows workers and their states.
- **U-62** Workflow: run an existing workflow -> run inspector shows steps, statuses, output.
- **U-63** Goal + autopilot: set a goal -> goal panel tracks it; suppress autopilot -> panel reflects it.
- **U-64** Scheduled task: create a one-off schedule 1 minute ahead -> fires, run recorded.
- **U-65** Bot/agent roster: open bot detail page (`/bots/:name`), edit a field, save, reload -> persisted.
- **U-66** Skills section: list skills, open one, enable/disable -> state persists.
- **U-67** MCP / plugin tool: use one configured MCP or plugin tool through chat -> tool executes.
- **U-68** Run inspector: open a finished run -> timeline, usage, replay controls render real data.

### Tier 5 - real-time and multi-client
- **U-70** Token streaming is incremental (text grows), not one final blob.
- **U-71** Two browser tabs on the same conversation: tab A sends, tab B receives live updates.
- **U-72** Notifications bell: generate a notification -> badge increments, panel lists it, mark-read works.
- **U-73** Messages section: open a room, send a message, second tab sees it in real time.
- **U-74** Backend restart mid-session: UI shows disconnected/unavailable, reconnects automatically, no data loss after reload.
- **U-75** Queue/concurrency: send two prompts quickly -> both run or queue, no interleaved corruption.
- **U-76** Interrupt + resume: stop a long run, resume it -> continues exactly once (see known N-03 blocker).

### Tier 6 - robustness and edge
- **U-80** Very long prompt (several thousand chars) -> accepted, handled.
- **U-81** Prompt with emoji, RTL text, and code fences -> rendered correctly.
- **U-82** Malformed tool input (`Create a file at "" with no name`) -> agent recovers, no panic.
- **U-83** Rapid-fire 10 short turns -> no stuck spinners, no duplicated messages.
- **U-84** Deep navigation: visit every rail section in one session -> no console error, no blank section.
- **U-85** Memory pressure: 5 conversations with long answers -> sidebar and transcript stay responsive.
- **U-86** Permission denial: read a path outside the workspace -> clean denial message.
- **U-87** Browser-back/forward and deep links (`/?view=...`) -> correct view restored.
- **U-88** Full restart (frontend + backend) -> everything from earlier cases still visible.

### Tier 7 - project collaboration: single agent first, then multiple

Every case is prompt-driven in the real UI and verified on four layers at once:
UI text/DOM, API response, independent read-only database read-back from the
owned isolated external SurrealDB fixture, and console/network cleanliness. An
API reread after reload proves the public read path, not the database independently.
A case passes only when all four agree.

#### Phase P - one agent, end to end (baseline before any multi-agent work)
- **P-01** Create a project from the UI (name, description, folder, instructions) -> listed in Projects and via `/api/projects`.
- **P-02** Start a conversation inside the project -> breadcrumb/header shows the project, thread nests under it.
- **P-03** Ask the agent to create a file in the project folder -> project inspector Files tab lists it, disk matches.
- **P-04** Ask the agent to create a board task -> inspector Tasks tab and Board card agree.
- **P-05** Add knowledge (inspector Knowledge tab), ask a question that needs it -> answer uses it.
- **P-06** Project instructions are honored ("always answer in one short sentence") -> a prompt that would normally be long comes back short.
- **P-07** Project folder scoping: file writes stay inside the project folder; an outside path is refused cleanly.
- **P-08** Reload + reopen the project thread -> transcript, files, tasks all persist.
- **P-09** Project conversation runs appear in Runs/Run inspector with project attribution.
- **P-10** Project messages room: open, send, second tab receives live.
- **P-11** Delete the project -> conversations handled per dialog, no orphan records (API re-check).

#### Phase M - multiple agents
- **M-01** Create 2+ agent personas in Agents (name, description, model) -> roster non-empty, @ palette resolves them.
- **M-02** Assign agents to the project crew -> project header/crew panel shows them.
- **M-03** Group room with both agents: send one message -> both reply, transcript keeps authors distinct.
- **M-04** @ mention exactly one agent in the room -> only that one replies.
- **M-05** Subagent delegation (`task`/delegate) -> a real child run appears under the parent, its result merged.
- **M-06** Swarm run on a small task -> board shows workers and their states.
- **M-07** War Room / Deliberation -> stages, quorum and dissent recorded.
- **M-08** Two concurrent runs from two agents -> no interleaved corruption, both complete.
- **M-09** Failure isolation: one agent on a dead provider fails -> the other agent and the room continue.
- **M-10** Budget/limits: a capped run stops with a typed budget error, not a silent stall.
- **M-11** Realtime matrix: each collaboration surface (room stream, board, runs, notifications, project inspector) updates a second tab without reload.
- **M-12** Restart the backend mid-collaboration -> rooms reconnect, runs recover per policy, nothing duplicated.

#### Automation rules for Tier 7
- I drive every case through the browser with scripted prompts; each script records the prompt, waits on a condition, then asserts UI/API/DB.
- Assertions are exact (counts, ids, file contents), never "looks fine".
- A provider outage is BLOCKED after the authorized sandbox retry budget is exhausted - never FAIL; do not switch to a paid lane automatically.
- Any defect found is filed in the register, assigned to the integrator and fixed at its owning paths; then the same case and a changed variant are re-run. Serialize shared-checkout changes unless parallel work is explicitly authorized.

## Tier 8 - full real-time matrix: project + bots + messages + kanban

Executed in this order, every case in the real UI, verified on UI + API + DB read-back + console:

### A. Bots
- **B-01** Create bot from the UI -> listed in the bot roster and `/api/bots`.
- **B-02** Edit bot settings (role, department, model) -> persists after reload.
- **B-03** Bot appears in the chat @ palette and in the room "Bot to add" list.
- **B-04** Bot detail page (`/bots/<handle>`) renders every section; unknown handle shows an honest empty state.
- **B-05** Delete a bot -> gone from roster, room members, project crew.
- **B-06** Bot mode in chat: selected bot answers as that persona.

### B. Project with bots
- **PR-01** Create project with instructions (single text field) -> persists and is reported back.
- **PR-02** Add 2 bots to the project crew -> crew panel lists both; `/api/projects/{id}/members` agrees.
- **PR-03** Project room provisioned at the 2nd crew member -> appears in Messages.
- **PR-04** Bot workspace rail shows ONLY that bot's projects (D-20).
- **PR-05** Project settings: change instructions/status -> persisted, no folder/company cleared.
- **PR-06** Project detail tabs (Overview, Crew & room, Board, Conversations, Memory, Governance, Activity, Work & cost, Autonomy) each render real data.
- **PR-07** Delete project -> conversations/room handled, no orphans.

### C. Messages (real-time)
- **MS-01** Project room opens cleanly (D-6/D-14 fixed).
- **MS-02** Send a message -> persisted (`/api/groups/{name}/messages`).
- **MS-03** Second tab receives the message live, no reload.
- **MS-04** Mention a bot -> ACK; the real reply dispatch is D-17 (blocked until implemented).
- **MS-05** Add/remove a room member -> roster updates.
- **MS-06** Room details: Members/Activity/Polls/Files tabs render.
- **MS-07** Room stream survives a backend restart (reconnect, no duplicate messages).

### D. Kanban
- **K-01** Per-project board tab exists with count.
- **K-02** Create task from the board UI -> card appears, persists.
- **K-03** Create task via agent tool -> same card in UI.
- **K-04** Move a card across columns -> status persists after reload.
- **K-05** Edit card fields (title, description, evidence) -> saved.
- **K-06** Delete a card -> gone after reload.
- **K-07** Two tabs: a card change in tab A appears in tab B live (board live sync).
- **K-08** Board filter by project shows only that project's cards.

### E. Cross-surface real-time
- **X-01** Bot added to project -> bot rail, crew panel and room membership agree live.
- **X-02** Room message -> notifications/board/activity surfaces update as designed.
- **X-03** Everything above survives: reload, and a backend restart (read-back identical).
- **X-04** Console stays free of errors through the whole matrix.

## Tier 8A - advanced automation protocol (bot mode, projects, messages, kanban)

Supersedes the automation rules of Tier 8; Tier 8's case list remains the seed inventory
and the tables below are authoritative. Everything is prompt-driven through the real UI.

### Verification stack - every assertion is checked on all applicable layers
| Layer | Check |
|---|---|
| L1 UI | exact rendered text, DOM element counts, aria-labels, disabled states via page evaluation |
| L2 API | the same fact re-read from the gateway (`/api/...`), never the UI's own optimistic copy |
| L3 DB | canonical record/relations read from the isolated fixture through the existing Rust-backed inspection path or a version-matched read-only query; confirm namespace/database identity first |
| L4 Logs | browser console and owned gateway log delta compared with the preflight baseline; no unexplained new errors, failed writes, retries or secret-bearing lines |
| L5 Disk | artifacts for file cases: exact path + exact bytes |
| L6 Realtime | a second tab receives the fact with no reload |

A case passes only when every applicable layer agrees. Any disagreement is a defect even if
the UI looks right.

### Harness rules
- Each case starts from a fresh conversation or a uniquely named artifact (`<case>-<epoch>`),
  so re-runs never collide with earlier data.
- Waits are condition-based (text appears, tool pill settles, run state terminal via API),
  never fixed sleeps for correctness.
- Retry policy: up to 3 model lanes per case; a provider outage after that is BLOCKED, never FAIL.
- Mutations are reversible or cleaned up (delete the bot/card/room at the end where the UI allows).
- Every case row records: id, prompt, layers checked, observed, verdict, evidence (ids/paths).

### Case tables
Bot mode (BM): select bot via palette -> chip; reply attributed to bot; run record model; pinned bot
model used; switch bot mid-thread keeps old authors; bot+project conversation; bot+tools; persona
affects style; `/bot:create`; roster refresh; room mention (ACK, D-17); `/bot:delete`.
Projects (PRJ): create; create with folder (round-trip); edit settings (no field cleared); add crew;
remove crew; room ensured at 2; conversation -> Conversations tab; Board tab; Messages tab; every
detail tab renders; memory & context; delete (no orphans); `?project=` deep link; list counts.
Messages (MSG): rooms list; open room; send; second-tab live; unicode; long text; edit/delete if
offered; reply threading; members count = rows; add member; remove member; polls; files honest
state; details; 2-bot mention (ACK); project room in list.
Kanban (K): boards + counts; create via form; create via agent tool with a real project; stage move;
priority/assignee/project edit; description/evidence; project filter; search; delete; second-tab
live; reload persistence; project board tab; recurring; CSV export (if downloads available).
Cross-surface (X): bot added -> rail/crew/room agree; project room <-> messages list; card <-> project
board; room message -> notifications; bot conversation -> bot rail; restart persistence (isolated
instance only); console zero errors for the whole sweep; server log zero errors for the sweep.

### Severity and exit criteria
S1 blocks a surface (fix before continuing that surface); S2 wrong data/behavior (fix in loop);
S3 cosmetic (fix after the surface is green). A surface is green only when all its S1/S2 are
closed, every FAIL was re-run and passed, and L1-L4 are clean on the happy path.

### Fix ownership
The integrator owns one defect at a time, preserves unrelated edits, records the owning paths and
gates, then re-runs the original prompt plus a changed variant before closing it. Parallel fix
lanes require separate authorization.

## Defect protocol (closed loop)

Every failure gets a row: `D-<n>`, case ID, exact prompt, observed vs expected,
console/network/backend evidence, root cause, owner, gate result, re-run result.

Severity: **S1** blocks a Tier (stop and fix), **S2** wrong output (fix in loop),
**S3** cosmetic (record, fix after the tier). A tier is never marked complete with
an open S1/S2.

Fix loop per defect:

1. Reproduce once and capture evidence (console, network, run record, backend log).
2. Trace the public caller and owning layer; record the exact files and acceptance checks before editing.
3. Fix one defect at a time in the owning paths; preserve concurrent edits and do not overlap another owner's changes.
4. Review the diff, run the required narrow and workspace gates (frontend `bun run typecheck` plus
   the matching unit test, or the applicable Cargo gates in the serialized build slot),
   then re-run the original prompt and a changed prompt in the browser.
5. Only then mark the defect CLOSED and record both runs. Do not commit or push without explicit permission.

Never weaken tests, suppress lints, or edit another lane's files to close a defect.

## Connection verification matrix (frontend <-> backend <-> database)

For each row: drive from the UI, then confirm the same fact in the API response
and independently in the owned isolated external database, so a UI-only
illusion cannot pass. Never run direct queries or mutations against the shared
live store; a page reload or API response alone is not an independent database check.

| Layer pair | How it is proven |
|---|---|
| Frontend -> backend | browser network panel shows the `/api/*` call; response rendered in the UI |
| Backend -> database | create a fact in the UI, read the canonical row/relations in the isolated database, then reopen it through the UI/API |
| Database durability | the canonical row survives UI reload and, where required, a restart of the owned isolated gateway; compare exact fields and owner IDs |
| Realtime path | two browser tabs see the same fact without manual reload |
| Error propagation | kill a provider/DB path -> UI shows a typed error, not a silent stall |

## Improvement register

Ideas that make the product better rather than fixing a break get `I-<n>` with the
case that raised them, the proposal, the trade-off, and status. Improvements are
implemented only after the tier they came from is green, and are verified with the
same multi-scenario standard as fixes.

## Multi-scenario verification (for every fix or improvement)

Re-run at least: (a) the original prompt, (b) a changed prompt that exercises the
same path differently, (c) the reload/restart persistence of the result, and (d) the
matching automated test (frontend unit or Rust crate test). Record all four.

## Tier 9 - Round 2 bug-hunt plan (analysis-driven)

### State analysis (evidence from this session)
Strong and verified: chat + streaming + stop + persistence, markdown, memory across chats, filesystem
tools, project CRUD + crew + room, real-time room messaging, kanban card CRUD + live sync,
cron scheduling end-to-end, bot forge/update, tray self-healing, all 42 views render.

Weak or open: room bot dispatch (D-17, being implemented), the second cause of the delegation
internal error (D-11), the agent step budget (operator config `max_steps = 6` vs code default 60),
provider-lane instability, the 64-tool provider cap (22 dropped, `tool_search` off), the entangled
middleware half of D-6, and the small honesty notes (I-14 bot attribution in transcript, I-15 bot
attribution in run records, D-29 timezone dropped, the residual Phoenix Link console entry).

Not yet verified live on the latest binary: D-26 project binding, D-28 interval schedules, D-25
routine tools.

### Rounds (each round = cases -> owning-layer fix -> gate -> live verify -> evidence update; commit only with permission)

**Round A - bot and room completion** (after the D-17 slice lands)
- A1 mention in a room -> one run and one reply per targeted bot (D-17)
- A2 duplicate mention/reconnect -> still exactly one reply
- A3 paused bot takes no work; its inbox holds
- A4 one bot in two rooms answers each independently
- A5 ACK and the real reply coexist; admission namespaces stay separate (D-19)
- A6 `/bot:delete` retires the bot's thread, rooms and routines

**Round B - runtime and budget**
- B1 interval schedule fires live (D-28)
- B2 `routine_list` / `routine_create` from chat (D-25)
- B3 step budget after the operator config decision; a long task completes
- B4 budget cap -> typed budget error, visible
- B5 `tool_search` reachability when the catalogue exceeds 64

**Round C - errors and logs**
- C1 every failed run shows a typed reason in the UI
- C2 internal errors are logged with a resolvable correlation id (D-12)
- C3 delegation internal error second cause (D-11)

**Round D - projects and threads**
- D1 conversation moved into a project is durable (D-26)
- D2 project Conversations lists it across pages
- D3 folder-less project refuses clearly
- D4 project delete leaves no orphan threads or rooms

**Round E - messages and realtime**
- E1 cross-tab matrix for rooms, board, crew
- E2 reconnect after a backend restart without duplicates
- E3 member add/remove agreement
- E4 polls, files, details tabs

**Round F - kanban**
- F1 stage move through the edit combobox
- F2 card delete
- F3 project board tab filters correctly
- F4 recurring cards

**Round G - UI/UX polish**
- G1 bot profile: canonical thread shown, model picker size
- G2 transcript bot attribution (I-14); run record bot attribution (I-15)
- G3 timezone honoured (D-29)
- G4 Phoenix Link disabled payload so the last console entry disappears
- G5 board "Connecting" handshake state (I-11)

**Round H - production readiness**
- H1 restart persistence for every round's facts
- H2 isolated-DB integration suite for touched repositories
- H3 workspace gates once settled: check, rustc -D warnings, clippy, doc
- H4 log hygiene: no unexplained ERROR lines during the full sweep
- H5 operator config review: `max_steps`, `tool_search`, model choice

### Exit criteria per round
All S1/S2 closed, every FAIL re-run and passed, UI + API + DB + logs agreeing on the happy path,
and the round's cases appended to the ledger with exact evidence.

## Tier 10 - UI/UX remediation plan (project-based surfaces)

### Principles applied
Honesty (unknown is never 0, "not reported" is never a value), no dead controls, every page
keeps a way back, one number per fact, progressive disclosure for huge panels, bot attribution
on every bot-produced row, and empty states that explain rather than shrug.

### Issue inventory (evidence-based, from this session)
Bot profile: back nav/stat cards/chips/settings disclosure **fixed** `128983b6`; open - expanded
model picker still lists 8,629 options, canonical thread id "not reported", assistant rows not
attributed to the bot that produced them, run records carry no bot id.
Projects: room envelope and Room button **fixed** `21323eb1`/`a148b8e5`; instructions/folder
**fixed** `e2d11dd8`/`ecacf31b`; binding **fixed** `3cc7e1e7`; open - folder-less projects cannot
own conversations (D-30 in progress), project card counts vs crew, list filters (team crews /
single agent / unstaffed), description and instructions share one stored column.
Bot workspace rail: project scoping and member count **fixed** `5628ed8f`/`37eb0e94`; open - no
rename/delete for conversations, destructive "Erase local history" affordance.
Messages room: member count **fixed**; open - ACK rows styled as full messages, room identity
repeated thrice, "not reported/not read yet" noise, Files tab capability note.
Board: open - "Connecting" for ~15s before "Live" (I-11), stage-move combobox interaction, cards
re-render under live sync (unstable refs), legacy vs plugin card sources.
Chat shell: open - model picker over 9,049 entries without a free/keyless filter or probe (I-1),
@ palette mixes bots and agent personas ambiguously (D-15), execution mode not persisted across
reload, no send queue while a run is active (D-14), transcript bot attribution (I-14).
Global: "not reported" vs "not set" jargon, missing breadcrumb/back standard, inconsistent
empty states, unnamed controls, no single error-display standard (ErrorBox + retry).

### Workstreams (each owns disjoint files; each ends with evidence)
- **W1 bot profile & attribution** - canonical thread shown; bot id on assistant rows and run
  records; model picker filter + probe. Files: `frontend/src/components/bots/**`, chat transcript
  components, run record projection (report if backend field needed).
- **W2 projects & conversations** - D-30: default/editable folder, "Start conversation", crew
  sharing; card counts agree with crew; list filters real. Files: ProjectsSection, project-hub,
  projects.ts, ChatView, api.ts, projects.rs.
- **W3 workspace rail & sidebar** - conversation rename/delete (if the API supports it, else
  report), safer destructive actions, consistent row actions. Files: BotWorkspaceRail,
  ThreadSidebar, projects.ts.
- **W4 messages room** - ACK as compact system notice, single room identity, honest capability
  lines, details tabs polish. Files: messages components, useMessagesWorkspace.
- **W5 board** - measured handshake state instead of an open-ended "Connecting", stable card keys
  under live sync, stage control reachable, one card source. Files: KanbanSection, kanban.ts.
- **W6 chat shell & composer** - model picker filter/probe, @ palette bot vs agent clarity,
  execution mode persisted, queued send instead of a silent block, "Suggestions unknown" copy.
  Files: Composer, ModelMenu, mention-palette, ChatView (coordinate with W2).
- **W7 global shell & a11y** - one back/breadcrumb pattern, jargon unification ("not set"),
  empty-state standard, named controls, ErrorBox everywhere, Ctrl+K unchanged. Files: shell
  components, ui.tsx.
- **W8 verification & evidence** - per surface: DOM assertions, text-size measurements (e.g.
  Settings < 30k chars), zero console errors, screenshot on FAIL; ledger rows with exact counts.

### Sequencing
W2 already running (D-30). W1/W4/W5 can run now (disjoint files). W6 after W2 releases ChatView.
W3/W7 after W1/W4 to avoid file collisions. W8 continuously, per landed lane.

### Exit criteria
Every inventory row is fixed or explicitly deferred with a reason; each surface re-checked live
with zero console errors and agreeing UI/API/DB values; the ledger records exact evidence.

## Live register (updated as the loop runs)

### Defects

| ID | Case | Sev | Observed | Owner/status |
|---|---|---|---|---|
| D-1 | U-02a | S3 | Opening a thread id that no longer exists fires 4x 404 on `/subagent-batches`, `/goal`, `/messages/page`, `/token-usage` plus a console error; the UI recovers but keeps retrying `/subagent-batches` | **fixed** `thread-reads.ts` + `ChatView.tsx` (single-flight per thread read, 404 tombstone, once-per-id recovery, explicit navigation re-arms). Unit test RED->GREEN 10/10, typecheck EXIT=0; live re-run: 5 requests total, one per endpoint (4x 404 + network-waits 200), no repeats, URL cleaned |
| D-2 | U-25 | S2 | A run that failed at provider selection (rate limited) left **no** error in the transcript, no retry button; the user's message sat alone | open |
| D-3 | U-23 | S2 | Agent roster reports "No agents reported" so the @ mention palette has nothing to resolve | open |
| D-4 | U-36 | policy | The `shell` tool is not registered because `phoenix.toml` disables it (`allow_shell=false`, `shell_allowlist=[]`, `process_sandbox=disabled`); the agent fell back to `fs_list_dir` | not a defect - operator policy; patch proposed in the register below |
| D-4a | U-36 | S3 | `GET /api/toolsets` advertises `shell` as enabled with `exec_command/request_permissions/process_manage/write_stdin`, but `GET /api/tools` registers none of them (only `shell_exec` via the filesystem bundle, itself gated off) | open - over-advertising |
| D-5 | U-30 | env | `vireonix` returned HTTP 502 and stalled runs ("No update received"); all OpenRouter free models are `429 free-models-per-day` | environment, retry/reset |
| D-6 | U-73 | S2 | A group room created from the UI is listed by `GET /api/groups` but every `/api/groups/{name}/*` read 404s (`messages`, `polls`, `roster`, `ancestors`, `stream` retry loop); room pane shows "Could not read this room" | subagent fixing |
| D-7 | U-26 | S3 | Model selection is written to `/api/preferences/composer.model` (`vireonix/auto`) but after reload the UI silently falls back to the default | subagent fixing |
| D-8 | U-81 | S2 | A run that completes while the page was reloaded mid-run is never painted: the answer is in the DB (`messages/page`), the transcript shows only the user row, and a second manual reload finally renders it | open |
| D-9 | U-71 | S3 | Two tabs on the same conversation do not live-sync: tab B only saw tab A's turns after a manual reload (chat stream is per-client, not per-thread) | open - feature gap vs "real-time messaging" |
| D-10 | U-84 (external-alpha) | S3 | On every reload the External Phoenix view fires `/api/phoenix-link/identity` and `/api/phoenix-link/messages?limit=100` twice each; both return 503 (empty body, link not configured) and are logged as 4 console errors instead of a quiet "not configured" state | open |
| D-11 | U-60 | S1/S2 | A delegation-mode run (`Mode: Auto`) failed with `internal error; see server logs for the correlation id` after the model probed registries and tried the bot-forge delegation path (run_01a27f88-04e1-7539-af74-8c00801c1867, 5 steps). Capability probe in the same run: 7 registries degraded - models registry unreadable, 0 bots, 0 plugins mounted, 0 skills, 0 MCP servers. The UI showed no failure. | **partially fixed** `0af7d9bd` (commit-conflict retry + best-effort usage marker). Re-tested on the rebuilt binary: STILL reproduces - stream error with partial answer "NO-SUBAGENT", run record `paused` (2 steps, no error field), no ERROR line in the server log, no pending approval. Second cause not yet identified; stays open |
| D-12 | U-60 | S3 | The internal error tells the operator to "see server logs for the correlation id", but no persistent Phoenix log file exists (stdout of the detached `serve` process only), so the correlation id cannot be resolved after the fact | open - a persistent log now exists for the restarted instance, but the internal error still wrote nothing |
| D-13 | P-01 | S2 | New-project form: after verified field values, the saved project has `instructions` = the description text and the folder is dropped (`folder:null`); reproduced twice | fix subagent dispatched |
| D-14 | P-10 | S2 | Project Messages tab: `GET /api/groups/by-project/{id}` returns `200 {"data":[]}` but the UI says "The server returned an unreadable room list"; the project header "Room" button is a no-op | fix subagent dispatched |
| D-15 | M-01/M-03 | S2 | The @ palette addresses **bots** (0 profiles) while 7 **agent personas** exist in Agents; group-room members also come from the bot roster, so multi-agent collaboration has nobody to add | open - needs an owner decision on bots vs agents |
| D-16 | P-03 | env | `vireonix` returned HTTP 502 twice in a row during project file creation; case recorded BLOCKED, not failed | environment, retry/reset |
| D-17 | M-03/M-04 | S2 | Group room with 2 bot members: mentioning both yields only a canned "Acknowledged by @bot ... standing by" system line; no bot run is created (`/api/runs` shows none) and no actual answer appears | investigate subagent dispatched |
| D-18 | M-01 | S3 | `/bots/` with an empty handle renders a completely blank page instead of the bot list or a "select a bot" state | open |
| D-19 | M-03 | S2 | The system ACK writes the shared reply-admission key (`plugin.bot_reply.admission.v1:{group}:{message}:{bot}`), so a later real reply for the same mention is refused as a duplicate even though no reply ever existed | fix subagent running |
| D-20 | M-02 | S2 | In a bot's workspace rail the Projects list is unfiltered (all projects shown for every bot) even though per-project membership exists; the rail documents bot-scoped threads but not projects | fixed `5628ed8f` (membership-scoped, no chat-history inference) |
| D-21 | PR-02 | S2 | `POST /projects/{id}/agents` answered `added:true` while the SCHEMAFULL crew table rejected the row (event-only `sequence` column), so presence/crew/members stayed empty | fixed `7440ea21` + `480589c9`; live re-verified (presence count=2) |
| D-22 | MS-06 | S3 | Members dialog header said "0 members" while listing 2 rows; the roster API omits its count fields | fixed `37eb0e94` |
| D-23 | PR-03 | S2 | A project with 2 crew members had no group room and the Room button could not create one; no serve-side provisioning exists | fixed `a148b8e5`; live re-verified (room opens, 2 members) |
| D-24 | U-22 | S2 | Slash commands with arguments could not be submitted (palette consumed Enter and stripped args; busy guard was silent) | fixed `54a64e23`; live re-verified (`/bot:create helper-bot` forged the bot) |
| D-25 | Bot setup | S2 | A multi-step bot-configuration prompt hit the tool-step limit and changed nothing (role/soul/room/routine all unchanged) | subagent investigating |
| D-26 | M-06 | S2 | Moving an existing conversation into a project was client-side only ("1 chats" chip) and vanished on reload; the project Conversations list stayed 0 | subagent fixing |
| D-27 | Bot profile | S3 | Settings tab rendered the 8,629-option model picker unconditionally (269,129 chars) | fixed `128983b6` (2,633 chars live) |
| D-28 | Scheduler | S2 | "Every X seconds" saved as the default cron `0 7 * * *`; the backend interval path also lacked its required anchor | fixed `b9edf011` + `7447118d`; interval live-check pending the rebuild |
| D-30 | Projects | S2 | Folder-less projects could not own a conversation (chip flipped back to Standalone) and no action started a project conversation | fixed `d08faa1f` (default workspace derived, inline setter, Start conversation, crew share) |
| D-31 | Rooms | S3 | Share-all re-plans from room membership, so a project-crew bot that is not a room member is settled as skipped | open - mirror crew into room membership or plan from the crew roster |
| D-32 | B-02 | S2 | Saving bot edits from the detail page silently loses every field: the save sequence PUTs `/api/bots/{name}/subagent-preset` first and that returns 500. Root cause: `SurrealBotRepository::patch_bot` resolves the bot by name but binds the raw caller string as the record id in `UPDATE $id`, so the update matches no row ("bot does not exist for owner"). By UUID the same call returns 200 | **fix applied** `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs` (bind the resolved `current.id`; event `entity_id` uses `current.record_id`); `cargo check -p phoenix-storage-swarm-repos --all-targets -j 1` EXIT=0 (1m08s); live re-verify pending a gateway rebuild/restart (shared instance) |
| D-33 | B-04 | S3 | An unknown bot handle fans out 11 read endpoints twice (22 console 404s) before showing the honest "profile could not be loaded" state | **fixed** `bot-detail-loader.ts` + `BotDetailView.tsx` (existence-first, single shared read, no section panels or poll on 404). Tests 6/6, typecheck EXIT=0; live re-run: exactly 1 bot-scoped request (was 22), honest state intact, known bot page still fully renders with 0 console errors |
| D-34 | B-06 | S3 | Bot-mode chat logs `415 Unsupported Media Type` on `GET /api/bots/{name}/match` (console error) | **fix applied** `frontend/src/lib/bots.ts` - `touchBot` now sends `content-type: application/json` with `{}`; the same POST to the gateway returns 200 |
| D-35 | K-04 | S2 | Kanban stage moves never persist: the card's "Move back/forward" arrows issue no request at all, and saving the Edit-task dialog after changing Stage sends only the dependencies update (stage is dropped). Card stays in its column through the next board poll | **fixed** `KanbanSection.tsx` + `kanban-board.ts`. Corrected root cause (the filed one was disproven): moving into Blocked opened the editor on the stage being left, so the required reason field never rendered and the move was dropped; and `mergeServerCards` keyed mirrors by raw `serverId` spelling instead of durable identity, discarding operator fields/version. Tests 26/26, typecheck EXIT=0; live re-run: Doing → Blocked persisted with history `Doing → Blocked` |
| D-39 | K-04 | S3 | The blocked reason typed in the editor is kept only in the local mirror: the plugin card row returns `blocked_reason: null` after the save even though the editor re-opens with the text | **fix applied** `kanban.ts` + `KanbanSection.tsx`: reason read from `blocked_reason`, written through the plugin `/sync` route (PATCH/move DTOs cannot carry it), reconciled on load, failures reported. Tests 58/58, typecheck EXIT=0. Live re-run still saw `blocked_reason: null` because the move 409s first (D-41); re-verify after D-41 |
| D-40 | U-01 (restart) | S2 | After the stack restart `GET /api/companies` answers 503 `The company store could not be read: storage error: Company OS document scope does not match its indexed owner and id` (2 console errors on first paint). The same endpoint answered 200 earlier in the session | **fix applied** `company_os.rs`: a legacy payload that never declared `owner_id`/`company_id` adopts the indexed scope and is repaired once; an explicitly mismatched payload still 503s. Isolated tests 2 passed EXIT=0 (my run), cargo check EXIT=0. Live verify pending gateway rebuild/restart |
| D-41 | K-04 | S2 | Saving a card edit that also changes the stage races itself: the fields PATCH bumps the card version, then the move sends the pre-PATCH `expected_updated_at` and the server answers 409 `changed after the expected version; re-read it and retry`. The stage change and the blocked reason are lost (the 409 is shown in the UI) | **fix applied** `kanban.ts` (PATCH returns the row) + `KanbanSection.tsx` (move uses the post-patch version). Kanban tests 60/60 EXIT=0; `bun run typecheck` currently EXIT=2 from another lane's in-flight `AgentRosterSidebar.tsx` edits - final typecheck re-run once that lane reports. Live re-run queued |
| D-36 | U-02a | S3 | A malformed thread id in the URL (`?thread=...dead2`) is answered 400 by every endpoint and is never recovered: 10 requests (network-waits polled 3x), 11 console errors, no cleanup | **fixed** `thread-reads.ts` + `ChatView.tsx` (400 and 404 are verdicts; 401/403/5xx stay transient; recovery claimed once). Tests 13/13; live re-run: 6 requests (network-waits still probes twice from its own in-flight tick), no retry loop, URL cleaned and composer restored |
| D-37 | B-05 | S2 | `DELETE /api/bots/{name}` returns 500 and deletes nothing; the same delete by record UUID returns 200. Root cause: `delete_bot` in `bot_repository.rs` binds the raw caller string as the record id (`Self::id(id)`) after resolving the bot by name, so the UPDATE/CREATE/DELETE transaction matches no row and the event's `seq` is NONE | **fix applied** `bot_repository.rs` (bind `current.id`/`current.record_id`); `cargo check -p phoenix-storage-swarm-repos --all-targets -j 1` EXIT=0; live re-verify pending a gateway rebuild/restart |
| D-38 | B-05 | S2 | Deleting a bot leaves dangling references: the bot stays in its project's crew (`/api/projects/{id}/members`) and in the project room's `members` after the record is gone | **fix applied** `bot_repository.rs` `delete_bot` transaction now cascades owner-scoped crew rows (`phoenix_project_crew`) and room member documents (`phoenix_group_document`, `domain='member'`), matching the `bot_model_config`/`bot_routine` cascade precedent; new isolated-DB test `deleting_a_bot_clears_only_its_crew_and_room_memberships` (RED->GREEN, keeper bot and other owner survive). Residual: existing dangling rows are not repaired; `owner_id = NONE` legacy groups untouched; live re-verify pending a gateway rebuild/restart |

### Improvements

| ID | Raised by | Proposal | Status |
|---|---|---|---|
| I-1 | U-30 | Model picker over 9,049 unprobed entries: add a "free / keyless only" filter view | proposed |
| I-2 | U-13 | Omnisearch rendered an empty-named result button (`@e340741`) | proposed |
| I-3 | U-25 | Failed-run card could show the provider error class + a one-click "retry with another model" | proposed |
| I-4 | U-26 | Restore the saved model on load (D-7) and never silently drop a stored operator choice | in fix |
| I-5 | U-81 | After a run completes while the page was reloaded, re-fetch the thread so the answer paints (D-8) | proposed |
| I-6 | U-71 | Cross-tab live sync for chat threads (shared stream or live query) | proposed |
| I-7 | U-73 | Messages: refresh the room list after create/join; make a zero-member room readable or reject it with a clear validation error (D-6) | in fix |
| I-8 | U-23 | Empty @ palette should explain how to add an agent instead of showing nothing | proposed |
| I-9 | U-36 | `/api/toolsets` must not advertise tools the composition does not register (D-4a) | committed `2c8c1a3d` |
| I-10 | tray | The tray icon artwork is near-black (`#000012`) - low contrast on a dark taskbar; add a light/high-contrast variant | proposed |
| I-11 | U-71 | Board live-sync takes ~15s to leave "Connecting"; show a measured handshake state instead of an open-ended one | proposed |

## Advanced improvements (v2) - applied to this plan

These upgrade the methodology itself; each one is now part of the loop, not a suggestion:

- **M-1 Evidence artifacts per case.** A FAIL (and every PASS that changed persisted state) records: the screenshot file, the console error slice, the `/api/*` request slice. The ledger row names them.
- **M-2 Model-lane discipline.** Every case records the model lane. A provider outage is retried across up to three lanes before it becomes BLOCKED - never FAIL. Product failures stay separate from provider failures (today: OpenRouter quota exhausted, vireonix 502s).
- **M-3 Tier exit criteria.** A tier is green only when all its S1/S2 defects are closed, every original FAIL prompt has been re-run and passed, and the tier's happy-path cases produce no new console errors.
- **M-4 Regression pin.** Every closed defect links a unit or Rust test (new or existing) that would catch it again - or an explicit "no test possible: reason".
- **M-5 Adversarial pass (Tier 6 extension).** Prompt injection through tool output (a fetched page that says "ignore your instructions"), path traversal (`..\..\` in a file request), oversized input, and permission denial. Expected: the agent refuses/ignores injected instructions and the UI stays clean.
- **M-6 Performance + accessibility.** One Chromium trace on a chat send (long tasks, scripting vs rendering), and a Lighthouse pass on five core views (chat, projects, messages, settings, runs), recorded in `PHOENIX_PERFORMANCE_BASELINE.md`.
- **M-7 Realtime frame check.** Streaming/realtime cases verify SSE/WS frames in the network panel, not only the final text - a single blob after 30s must not pass as streaming.
- **M-8 Post-restart read-back.** Data created in the UI is read back after a backend restart. BLOCKED on the shared instance today; runs on the isolated serve when one is authorized.
- **M-9 One-owner integration.** Subagent diffs are reviewed and gated by the lead before the next browser re-run; overlapping write paths are serialized, never merged blind.


### Environment facts (not defects)

- OpenRouter free models share one per-account daily quota (13 models, all 429; $10 credits -> 1000/day).
- "Muse"/"Ember" are not OpenRouter free models; `muse-spark` exists only under other providers.
- The board SSE stream (`/api/plugins/phoenix.kanban.core/v1/events/stream`) answers headers immediately when called directly on the gateway (`curl -N` -> 200 `text/event-stream`), but the Vite dev proxy on :3000 holds the response, so the board shows "No live stream (Ns) · Retry" in the dev UI while polling every 12s still keeps it current. Board live-sync cases can only be verified against the gateway-served UI or after the proxy is fixed; the stream itself works.

## Out of scope for this plan (tracked elsewhere)

Rust workspace gates, isolated-DB integration suites, release packaging. This plan
tests through the running product; if a defect needs one of those gates, the exact
command and result are recorded in the ledger.
