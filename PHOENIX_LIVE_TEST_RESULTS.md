# Phoenix live test results

Only commands that actually ran are listed. A declaration is not a result. Counts are exact.

## Executed and passing

| Date | Gate | Command | Result |
|---|---|---|---|
| 2026-12-13 | Frontend typecheck + unit | `bun run verify` (from `frontend`) | exit 0; typecheck clean; unit counts 3966 + 46 + 5 + 36, 0 failures |
| 2026-12-13 | Browser discovery | `bun run test:e2e --list` | exit 0; 22 tests in 3 files (runtime 11, five-systems 6, ui-surfaces 5). Discovery only - no browser executed |
| 2026-12-13 | Messages reply admission | `cargo test -p phoenix-messages` (isolated SurrealDB) | exit 0; 2 unit tests + 1 isolated-DB admission test passed |
| 2026-12-13 | Inventory | `node scripts/inventory/production-inventory.mjs --no-cargo` | exit 0; docs/STATUS.md + qa/status.json regenerated at `3268f55b` |
| 2026-12-13 | Endpoint manifest check | `node scripts/api/endpoint-manifest.mjs --check` | exit 1 before regeneration (stale); fresh generation 1592 endpoints at HEAD |
| 2026-12-14 | Storage-live delivery | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-storage-live` | exit 0; 20 passed / 0 failed |
| 2026-12-14 | Company-doc changefeed replay | isolated-store test | exit 0; 1 passed |
| 2026-12-14 | Clippy touched crates | `cargo clippy -p phoenix-storage-live --all-targets -- -D warnings`; `-p phoenix-surreal-engine --lib` | exit 0; clean |
| 2026-12-14 | Room isolation stream | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-api --test group_isolation_integration` | exit 0; 2 passed / 0 failed (cross-tenant + same-name no-cross-delivery with positive control) |
| 2026-12-14 | Messages admission/scoping | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-messages` | exit 0; 3 unit, bot_reply_admission 1, owner_scoping 1 |
| 2026-12-14 | Workflow plan pinning | `Run-IsolatedDbTests.ps1` → workflow_plan_pinning_integration T1–T4; kernel workflow_executor; phoenix-api-execution | T1–T4 4 passed / 0 failed; executor 8 passed; execution 13 passed; `cargo check --all-targets` exit 0 |
| 2026-12-15 | Gateway binary | `cargo build --locked -p phoenix-cli --bin phoenix -j 1` (`C:\phx-t`) | exit 0 in 9m30s; `phoenix 0.1.0` (171,530,240 bytes) |
| 2026-12-15 | Schema migration on external store | gateway startup against `ws://127.0.0.1:8000` | preflight database_latest=101 binary_latest=116 pending=15; migrations 102–116 applied with per-migration finish logs; repositories opened ok |
| 2026-12-15 | Gateway health | existing supervised instance (`C:\ProgramData\phoenix\bin\phoenix.exe`, PID 3352) on 127.0.0.1:8181; own launch exited 10048 (port in use) after migrations | `GET /health` → 200 `{"status":"ok","version":"0.1.0","autopilot_suppressed":false}` |
| 2026-12-15 | Real agent turn (scripted-output prompt) | `phoenix exec --json "Reply with exactly PHOENIX-READY. Do not use tools."` | exit 0; streamed `PH` → `PHOENIX` → `PHOENIX-READY`; `turn.completed` usage input 12122 / output 48 (reasoning 39); thread `thr_01a27654-0418-7427-9b61-e2c82a93e967` |
| 2026-12-15 | Scheduler automation durability | isolated store: work-repos automation 6/6; automations service 35/35; full phoenix-scheduler 127/127; `cargo check` exit 0 | exit 0; 0 failed |
| 2026-12-15 | Company-work atomicity | isolated store: company-work capability 9/9; host unit 3/3; phoenix-kanban 38/39 | exit 0; 1 pre-existing failure in untouched policy_hooks.rs |
| 2026-12-15 | Empty isolated serve boot | `phoenix serve` on a unique isolated namespace/DB | 43 migrations applied; ledger max 116; 5 data-backfill groups pending; staged 0026-0029 = 0 rows; preflight 0 -> 43 |
| 2026-12-15 | Interrupted migration resume | kill during migration 2, then `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` + resume on the same isolated DB | ledger 1 row after kill; validate refused startup (exit 1, 42 pending); resume reached 43 rows / 116; repeat boots identical fingerprints; crash-window backfill drill: memory_item 30000 -> 30000 rows (no duplicates) |
| 2026-12-15 | Restart with in-flight run and client stream | owned gateway restart; run `run_01a276d4-e537-704f-8199-16e8c4c01b8a`; client reconnect with `Last-Event-ID: 4` | run running -> paused with `run.recovered` (seq 5); reconnect received the missed event; 6 events, seq 0-5 unique, no duplicates |
| 2026-12-15 | BLOCKED: resume exactly once | root chat resume routes | interrupted run is recovered as resumable but both resume routes return 503 (typed repository does not expose `is_resumable_root_chat` / `is_resumable_subagent`) - recorded as defect N-03, not passed |
| 2026-12-15 | Work projection equivalence | isolated store workspace work 10/10; phoenix-kanban 41 pass / 1 pre-existing fail; frontend `bun run verify` typecheck clean, unit 3986/3987 (same pre-existing failure) | exit 0; no duplicate synthetic cards across views |
| 2026-12-15 | Frontend UI artifact refresh | `bun install --frozen-lockfile` + `bun run build` (frontend), served by the live gateway via ServeDir | install exit 0 (278 installs, no changes); build exit 0 in 13.93s; served index now `assets/index-C_2r26kA.js` + `index-DeXAH927.css`; previous `index-BoAKXjq1.js` returns 404 |
| 2026-12-15 | UI auto-update guard | `bun run check:dist` around a source touch, then `bun run build`, then full `bun run verify` | fresh exit 0; after touching `src/main.tsx` exit 1 naming the stale file and the rebuild command; after rebuild (13.15s) exit 0; full verify exit 0 |
| 2026-12-15 | Delegation claim + fleet truth | isolated store: claim service 5/5; fleet 6/6; clippy exit 0 on touched crates; full phoenix-orchestrator suite | exit 0 targeted; full suite 181 passed / 3 pre-existing failures |
| 2026-12-15 | sccache 0.21.0 upgrade verification | `Verify-Sccache.ps1` (isolated sccache server + throwaway target dir; phoenix-core built twice) | exit 0; build 1: 112.1s, 135 misses; isolated target cleaned; build 2: 24.5s, 135 hits / 0 misses |
| 2026-12-15 | Provider capability parity | `cargo check -p phoenix-models --all-targets`; registry, adapters, provider_parity suites | check exit 0; registry 12/12, adapters 15/15, parity 8/8; full lib 202/205 (3 pre-existing failures) |
| 2026-12-15 | CLI probe and reload truthfulness | capabilities suite; models module; `cargo check -p phoenix-cli` and `--no-default-features` | capabilities 7/7; models 17 pass / 14 pre-existing fail; both checks exit 0 |
| 2026-12-15 | Project collaboration + modes | `cargo test -p phoenix-api-execution --lib --features phoenix-tools/multimodal`; `bun run typecheck`; `bun run test` | 18 passed / 0 failed; typecheck exit 0; frontend 3989 passed / 4 pre-existing route pins |
| 2026-12-15 | Desktop gateway identity | src-tauri: `cargo test --lib -j 1`; `cargo check -j 1`; `cargo clippy --all-targets -j 1` | 23 passed / 0 failed; check exit 0; clippy exit 0 (9 pre-existing warnings) |
| 2026-12-15 | Bounded changefeed catch-up + retention recovery | `Run-IsolatedDbTests.ps1` + `cargo test -p phoenix-storage-live -j 1`, then `cargo test -p phoenix-storage-company-repos --lib company_doc_changefeed -j 1` | exit 0; storage-live 26 passed / 0 failed (230.65s); company-doc changefeed 2 passed / 0 failed (150.44s) |
| 2026-12-15 | F04b clippy | `cargo clippy -p phoenix-storage-live --all-targets --no-deps -j 1 -- -D warnings`; combined command with company-repos | storage-live exit 0 (6.91s); company-repos exit 101 with 4 pre-existing findings outside the change (`conversation.rs:9`, `conversation.rs:1237`, `agent_message_repository.rs:153`, `create_guarded_handoff` too_many_arguments) |
| 2026-12-15 | F16b / F16 admitted-run path | `cargo check -p phoenix-api --all-targets`; `cargo check -p phoenix-cli --all-targets` (reported by U lane, `-j 1`) | exit 0 both |
| 2026-12-15 | F16b admitted SSE replay/cancel + automation model truth | isolated wrapper `cargo test -p phoenix-api --lib admitted_sse -j 1` (final test code, log `C:\phx-t\f16b-api-tests10.log`); wrapper `cargo test -p phoenix-cli --lib automation_payload_model_is_the_model_that_runs_and_is_recorded_on_the_attempt -j 1` | 3 passed / 0 failed (224.26s); 1 passed / 0 failed (94.06s) |
| 2026-12-15 | F16b clippy | NOT RUN | Lane did not run clippy on touched crates; workspace clippy baseline is red in untouched code; not claimed as passed |

## 2026-12-16 - UI live closed-loop session (browser-driven)

Revision `3785a29f` + local diff; backend `phoenix serve` PID 4572 on 127.0.0.1:8181; Vite dev UI 127.0.0.1:3000; external SurrealDB ws://127.0.0.1:8000. Model lane: `vireonix/auto` (keyless) because every OpenRouter free model returns `429 free-models-per-day` for this account. Full plan: `PHOENIX_UI_LIVE_TEST_PLAN.md`.

| Case | Result | Evidence |
|---|---|---|
| U-00 preflight | PASS | `/api/health` 200 `{status:ok, database:true}`, `/api/ops/status` 200 |
| U-01 UI load | PASS with D-1 | shell renders; stale thread id `thr_01a24b58...` fires 4x 404 + console error, UI recovers |
| U-10 `hi` | PASS | streamed reply rendered; OpenRouter attempt first failed (`provider openrouter rate limited`), then `vireonix/auto` answered |
| U-11 context + memory | PASS | "Your name is Testy" -> "What is my name?" -> "Your name is Testy"; `memory_remember` ran |
| U-12 new conversation | PASS | welcome screen, old thread intact |
| U-13 search | PASS | Omni-search "hi" returned matching conversations incl. archived |
| U-14/U-24 multiline | PASS | Shift+Enter inserted newline (`value="...\n"`), Enter sent one two-line message |
| U-15 markdown | PASS | DOM: 1 table, 2 `pre`, 1 list, 5 headings after the reply |
| U-17 stop | PASS | "Stop generating" clicked -> stream stopped, send button back, stopped note + Try again |
| U-20 reload persistence | PASS | completed markdown reply still rendered after reload |
| U-21 empty guard | PASS (whitespace) | whitespace-only composer keeps Send disabled; initial empty state needs recheck |
| U-22 slash palette | PASS | `/` palette listed `/help` and `/schedule` from the server catalog |
| U-23 @ mention | BLOCKED | roster reports "No agents reported"; palette has nothing to resolve |
| U-25 failed-run feedback | FAIL -> D-2 | rate-limited run left no error/retry in the transcript |
| U-33/U-34 folder+file | PASS | `sandbox/u33/hello.txt` on disk, exact content `phoenix-ok` (10 bytes) via `fs_mkdir`/write/read |
| U-35 file edit | PASS | file now `phoenix-ok` + `line-2` |
| U-36 shell | BLOCKED by policy | `shell` not registered: `phoenix.toml` `allow_shell=false`, `shell_allowlist=[]`, `process_sandbox=disabled`; agent used `fs_list_dir` instead |
| U-39 memory across chats | PASS | stored ORCHID in one conversation, asked in another -> "Your project codeword is ORCHID" via `memory_recall`/`memory_context`/`memory_inspect` |
| U-41 tool failure path | PASS | invalid host -> clean error text, per-host cooldown explained, turn continued |
| U-50 create project | PASS | "UI Loop Test Project" in UI (All (1)) and `GET /api/projects`; id `prj_01a2...` |
| U-70 incremental streaming | PASS | observed progressive states (Starting -> tool pills -> partial text -> final) across runs |
| U-71 two tabs | FAIL -> D-9 | tab B (same thread) did not receive tab A's turns live; after manual reload it showed them |
| U-72 notifications | PARTIAL | bell panel: 20 unread, per-item Read, All read, toggles render; inbox not cleared to avoid mutating operator state |
| U-73 messages realtime | FAIL -> D-6 | group room created in UI (grp_01a27f69...) is listed by `/api/groups` but all `/api/groups/{name}/*` reads 404; stream retries in a loop |
| U-81 unicode | PASS with D-8 | `🐦🔥 مرحبا fn main() {}` stored and rendered (after a second reload - see D-8) |
| U-84/U-87 all views | PASS | all 42 registry views render via `/?view=<id>` deep links; no blank/error section (lazy chunks need ~3-4s) |
| U-26 model persistence | FAIL -> D-7 | server holds `composer.model = vireonix/auto`, UI falls back to default after reload |
| U-18/U-19 rename/delete | BLOCKED | no rename/delete affordance found in chat sidebar or inspector (only Pin) |
| U-74/U-88 restart | BLOCKED | shared live instance - AGENTS.md/handoff forbid stopping or reconfiguring it |

Defects opened: D-1..D-12 in `PHOENIX_UI_LIVE_TEST_PLAN.md`.

### Verified commits from this session (only gated work was committed)

| Commit | Scope | Gates |
|---|---|---|
| `ea9405cd` | Test plan + this ledger | docs |
| `b6b231e7` | Omnisearch accessible names, empty @ palette | typecheck 0; 7 new + 125 related tests |
| `84f943bd` | Dead-thread cleanup (D-1), server failure reasons in UI (D-2), saved model restored (D-7), settled runs repainted (D-8) | typecheck 0; 80/80 targeted; D-1/D-7 re-verified live |
| `2c8c1a3d` | `/api/toolsets` derived from registered tools (D-4a) | cargo check 0; new tests pass (23 pre-existing env failures) |
| `cd4b1da9` | Tray icon watchdog + heartbeat + wedged-host takeover | parse OK; cargo check 0; 3/3 tray tests; icon drop self-healed live |
| `b46678f8` | Group room resolved by display name or immutable id (D-6 layer 1) | cargo test 34/34 (4 new) |

Held back on purpose: the middleware half of D-6 (`crates/hosts/phoenix-api/src/lib.rs`) is gated green (check 0, 6 new tests) but that file also carries another lane's uncommitted edits, so it stays uncommitted until its owner integrates. The D-11 write-conflict fix is still in progress.


## 2026-12-17 - UI live preflight + first prompt turn (browser-driven)

Revision `77a4b87e` + local diff; backend `phoenix serve` on 127.0.0.1:8181 (`/api/health` 200, `/api/ops/status` 200 `database:true`); Vite dev UI 127.0.0.1:3000; external SurrealDB ws://127.0.0.1:8000. Model lane: `vireonix/auto` (Auto (Vireonix anonymous)). Plan: `PHOENIX_UI_LIVE_TEST_PLAN.md`.

| Case | Result | Evidence |
|---|---|---|
| U-00 preflight | PASS | `/api/health` 200 `{status:ok, version:0.1.0}`; `/api/ops/status` 200 `{database:true}` |
| U-01 UI load | PASS | shell renders (sidebar 48 nav controls, composer textarea present, 1715 chars body text); 0 console errors; 0 4xx/5xx among 88 first-paint `/api/*` requests |
| U-02 reload persistence | PASS | reload re-rendered the same shell (1708 chars), composer present, 0 console errors, 0 4xx/5xx |
| U-02a stale thread pointer | FAIL -> D-1 still open | `/?thread=thr_0199...dead`: 7x 404 (`subagent-batches`, `goal` x2, `messages/page` x2, `runs` x2) + 9 console errors (incl. 2x "Failed to fetch thread history ... thread not found"); UI recovers, composer usable |
| U-03 layout | PARTIAL / BLOCKED | at the available viewport (912x670): horizontal overflow 0, composer visible (642x36, bottom 556). Narrow/wide resize cannot be exercised - the browser tool set has no viewport control |
| U-10 `hi` | PASS with observations | typed in the real composer; streamed reply completed and rendered ("Hi! 👋 ..."); `POST /api/threads/thr_b04b1e2b.../runs/stream` 200 (SSE), run settled, 80.4k tokens, 3 tool calls. Observations: the agent called `messages_room_manage` (listed and created a room) for a plain "hi", and a transient 502 on `/suggestions` logged one console error during the turn (endpoint returns 200 `{data:[]}` afterwards) |

D-1: re-observed on this revision (still open in the register). No new defect rows beyond that; the `/suggestions` 502 and the room-creating tool calls are recorded here as evidence for triage.

### Phase 1 - bots (same session)

| Case | Result | Evidence |
|---|---|---|
| B-01 create bot | PASS | UI form -> `sweep-bot-d1217a` in `/api/bots` (total 4 -> 5) and in the roster after Refresh; id `d86aa581-7cc8-4efa-8204-c0656e49d498` |
| B-02 edit bot | FAIL -> D-32 | Save sequence: `PUT /api/bots/sweep-bot-d1217a/subagent-preset` 500 twice; `department` stayed `qa`, `display_name` stayed null, `updated_at` unchanged. By record UUID the same PUT returns 200. Fix applied in `bot_repository.rs`; cargo check EXIT=0; live re-verify pending restart |
| B-03 palette/room list | PASS (palette) | `@b` in the composer lists all 5 bots (tag rows + "Make this the agent for this chat" rows); note: `fill` does not update the React caret state - type mentions via key events. Room "Bot to add" list not yet checked |
| B-04 detail page | PASS with D-33 | `/bots/sweep-bot-d1217a` renders every section (identity, runtime, capabilities, tabs); unknown handle shows the honest "could not be loaded ... unknown, not empty" state but fires 11 endpoints x2 = 22 console 404s. `/bots/` (empty handle) redirects to `/?view=bots` and loads the roster - D-18 verified fixed at this revision |
| B-06 bot mode chat | PASS with attribution defect | Switch row set the chat agent to `sweep-bot-d1217a` (header/rail agree); prompt "Reply with exactly BOTMODE-OK..." answered `BOTMODE-OK. Do not use tools`; bubble is still labeled "Phoenix Assistant" (I-14); 415 console error on `/api/bots/.../match` (D-34); transient `/suggestions` 502 again |
| B-05 delete bot | FAIL -> D-37 + D-38 | UI More -> Delete -> Confirm: `DELETE /api/bots/sweep-bot-d1217a` 500, bot still in `/api/bots`; the same delete by UUID returned 200 and removed it. After deletion the bot still appeared in the project crew and the room's members |

### Phase 4 - kanban (same session)

| Case | Result | Evidence |
|---|---|---|
| Board load | PASS with env note | 3 plugin cards load; live stream reports "No live stream (16s) · Retry" in the dev UI because the Vite proxy holds the SSE response (gateway direct returns 200 text/event-stream); 12s polling keeps the board current. Zero console errors |
| K-02 create card via form | PASS | "New task" -> title/description/stage Doing/agent sweep-bot -> `POST .../cards` 201; plugin API now lists `card-5dbd6c19-3a8d-458e-87e8-4527e6db8a6f` (4 total) |
| K-04 move card | FAIL -> D-35 | "Move forward" arrow: no request, stage unchanged in API. Edit dialog Stage Doing -> Done + Save: only a dependencies POST was sent; card still `in_progress`. No move request exists in the network log for either path |
| K-06 delete card | PASS | Edit task -> Delete removed it: plugin API 3 cards, `Sweep card d1217a` absent |
| K-04 re-run after fix | PASS | after the D-35 lane's fix: Doing -> forward opens the editor on Blocked with the required reason field; saving persisted `column_id: blocked` and history `Doing → Blocked` in the plugin API. Residual D-39: the reason text stayed local-only (`blocked_reason: null`) |
| K-07 board stream | observed | the board pill showed "Live" on later loads (the SSE through the Vite proxy is not always held); two-tab board sync not re-run this session |

### Phase 3 - messages (same session)

| Case | Result | Evidence |
|---|---|---|
| MS-01 project room opens | PASS | `# project-prj_01a28184...` opens cleanly ("No messages yet", 2 members, composer) - no "Could not read this room", zero console errors |
| MS-02 send + persist | PASS | UI composer send -> `GET /api/groups/UI%20Loop%20Room/messages` returns `gmsg_01a28426707c757db366d08201fe9db9` author `operator` (11 rows) |
| MS-03 two-tab live | PASS | second tab (no reload) received `sweep-msg2-d1217a: live delivery check` from the first tab |
| MS-04 bot mention | PASS with notes | `@builder-bot reply with exactly SWEEP-REPLY-OK...` in the project room: system ACK plus a real bot-authored reply `SWEEP-REPLY-OK` (builder-bot) - D-17/D-19 did not reproduce here; admission did not refuse the reply after the ACK |
| MS-06 details tabs | PASS | Conversation details sheet: Members lists 4 rows (= header count) with an honest "no presence state" note; Activity renders real decisions; Polls shows an honest "No polls yet · New poll"; Files explains the capability limit and links to Files. No new console errors besides the recurring `/api/companies` 503 (D-40) |
| MS-env after restart | observed | after the stack restart the visible room set changed (`UI Loop Room` and its messages are no longer listed/readable, 8 demo rooms + 1 archived are), while bots and projects are unchanged - consistent with the boot-time owner-scope repair changing ownership visibility (same mechanism as D-40's root cause). Recorded as an environment fact, not a proven product bug |
| MS-edit/delete | NOT RUN | a message from the operator was sent to `# product-launch` (`gmsg_01a284956fe37155a0e59b2006f39a39`, persisted) but the per-message edit/delete actions were not reachable through the snapshot/find controls (hover-only, and the only edit control exposed belonged to a demo bot's message, which was left untouched). The test message stays in the room |
| Room naming wart | observed | Rooms named `#UI Loop Room`, `# #UI Loop Room`, `# ##UI Loop Room` coexist - agent-created rooms get a doubled `#`. Improvement candidate, not filed |

### Phase 2 - projects (same session)

| Case | Result | Evidence |
|---|---|---|
| PR-01 create project | PASS (with known wart) | `Sweep Project d1217a` `prj_01a284281a26704b90686493d684033e`: name, folder `...\\sandbox\\sweep-project-d1217a` and instructions marker all persisted correctly (D-13's folder drop gone); `description` still mirrors `instructions` (known merged column) |
| PR-02 crew add | PASS | `qa-helper` added via Crew roster: UI "Crew 1" and `/api/projects/{id}/members` lists the row (role worker, state active); second add `sweep-bot-d1217a` -> 2 members in UI and API |
| PR-03 room at 2 members | PARTIAL | No room auto-provisioned at the 2nd member (`/api/groups/by-project/{id}` returned 0). Clicking the project "Room" button created `grp_01a28429691f779186b89fc1dc7324d3` with both members and `project_id` set; Messages then lists it |

### Tier 1 - chat basics (same session)

| Case | Result | Evidence |
|---|---|---|
| U-17 stop mid-stream | PASS | long counting prompt -> "Stop generating" clicked after streaming started: stream halted, no spinner, honest note ("stopped locally ... server cancellation is not confirmed here; check Runs before retrying") + "Try again", composer idle |
| U-10b step budget (repeat) | FAIL -> known budget item | "hi" and a memory question ("What is the codeword?") triggered 13 unrelated tool calls (`kanban_board_manage`, `messages_room_manage`, `group_chat`, `project_manage`, `project_files_manage`...) at 65.1k tokens; one run failed `budget exhausted: agent reached the configured tool-step limit before producing a final response`, an earlier one on the vireonix 502. The memory answer never arrived, so BI-06 stays BLOCKED. Matches the plan's known "max_steps = 6 vs code default 60" weak point; the wasteful tool selection is the deeper cause |
| U-10c real-time prompt turn | PASS with nits | fresh prompt "Reply with exactly RT-CHECK-OK and nothing else. Do not use tools." sent through the real composer: streamed incrementally (streaming state sampled over time), completed with no error bubble, no tool calls, no new console errors (only the recurring `/api/companies` 503). Nits: the model echoed the instruction ("RT-CHECK-OK and nothing else. Do not use tools") instead of replying exactly RT-CHECK-OK; bot mode stayed on `iso-bot-d-d1217a` across "New conversation" (sticky selection - behavior worth a decision, not filed) |

Fixes applied and verified this session: D-1, D-33, D-35, D-36 (frontend; each with a RED->GREEN unit test and a live browser re-run), D-34 (`frontend/src/lib/bots.ts`; gateway POST returns 200), D-32 and D-37 (`bot_repository.rs`; cargo check EXIT=0), D-38 (`bot_repository.rs` delete cascade; `cargo check -p phoenix-storage-swarm-repos --all-targets -j 1` EXIT=0 and the isolated-DB test `deleting_a_bot_clears_only_its_crew_and_room_memberships` 1 passed / 0 failed EXIT=0 under my own `Run-IsolatedDbTests.ps1` run). Live re-verify of the Rust fixes needs a gateway rebuild/restart (shared instance, not authorized here; the stack was down at the end of the session anyway).

## Blocked / unrun (with the exact reason)

| Gate | Status | Reason |
|---|---|---|
| Per-bot isolation UI cases (BI-03/06/08/10/11) | BLOCKED | the in-app browser disconnected mid-session and the `browser` toolset was removed from the catalog; bot-mode switching cannot be driven without it. API-level parts of Phase 1A recorded in `PHOENIX_AUTONOMOUS_SWEEP_PLAN.md` |

| Gate | Status | Reason |
|---|---|---|
| Full browser E2E (`bun run test:e2e`) | BLOCKED | Needs `phoenix-verification` binary (Cargo) + fresh Vite verification artifact + external SurrealDB fixture |
| Workspace Rust gates (check/rustc/clippy/doc) | BLOCKED | Cargo slot saturated by parallel lanes; cold `-j 1` builds |
| Isolated DB workspace tests | BLOCKED | Same Cargo slot; isolated store wrapper available |
| Live gateway smoke (chat/bot/board/workflow/proactive/evolution) | BLOCKED | No fresh `phoenix.exe` until the shared target dir finishes rebuilding |
| Real provider turns | BLOCKED | Gateway not running yet; provider key present in `.env` |
| Performance measurements | NOT RUN | Requires a running gateway and fixtures; see PHOENIX_PERFORMANCE_BASELINE.md |

Rule: a zero-test or skipped result is never a pass. Unavailable integrations are BLOCKED or UNRUN, never PASSED.

## 2026-12-19 - subagents/swarms consolidation round (SWM-*, LIF4-*, TRU4-*, UX6-*)

Checkout moved during the round: another agent made bulk commits (`91c6e276 "hfj"`, `2b9852f0`, `5edd19b6 "gchg"`) that swept uncommitted lane work into HEAD, and other lanes kept committing (HEAD at this entry: `fd7f4137`). Every gate below ran on the tree as stated per row. DB-backed runs went through `powershell/tests/Run-IsolatedDbTests.ps1` (external SurrealDB test store on 127.0.0.1:18000); Cargo was serialized with `CARGO_TARGET_DIR=C:\phx-t`, `CARGO_INCREMENTAL=0`, `-j 1`.

| Gate | Command | Result |
|---|---|---|
| Phase-0 harness | `cargo test -p phoenix-api --test subagent_swarm_batch_harness` (isolated) | exit 0; 1 passed / 0 failed (75.30s) - 2 bots, 1 swarm, 1 batch seeded via the real router, counts equal rows, owner scope proven |
| Swarm supervisor pins | `cargo test -p phoenix-api --test swarm_supervisor_integration` (isolated) | exit 101 (expected RED); SWM-7 passed, SWM-3 (404), SWM-4 (405), host SWM-11 (running, live_tasks 1) failed at runtime |
| SWM-11 repository settle | `cargo test -p phoenix-storage-core-repos --lib swarm_repository` | RED exit 101 (2 failed) -> GREEN exit 0 (4 passed / 0 failed) |
| SWM-7 member limit | `cargo test -p phoenix-storage-core-repos --lib swarm_repository` | RED exit 101 (advertised 4096 vs enforced 32) -> GREEN exit 0 (5 passed / 0 failed) |
| LIF4-5 batch terminal state | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-storage-work-repos --lib batch_repository` | RED exit 101 (cancelled last task stamped completed) -> GREEN exit 0 (4 passed / 0 failed) |
| SWM-6 bot-delete cascade | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-storage-swarm-repos --lib deleting_a_bot_clears_only_its_dependent_rows` | first run BLOCKED (test-store "Connection reset" during schema apply); retry exit 0; 1 passed / 0 failed |
| SWM-3/4 storage capability | `cargo test -p phoenix-storage-surrealdb --test managed_subagent_repository` (isolated) | RED: `cargo check` against pre-change code exit 1 with 10x E0599; GREEN exit 0, 2 passed / 0 failed |
| W2 state properties | `cargo test -p phoenix-core --lib state` / `--lib workforce`; `cargo test -p phoenix-subagents --lib state` | exit 0 each; 30 / 10 / 12 passed, 0 failed (27 new characterization tests, no property failed) |
| CTR7-6 subagents catalog | `bun test tests/unit/subagents-catalog-rows.test.mjs` | RED exit 1 (6 failed) -> GREEN exit 0 (7 passed) |
| Team Ops rows | `bun test tests/unit/teamops.test.mjs` | exit 0 (27 passed); `bun run typecheck` exit 0 |
| Frontend full suite | `node --test tests/unit/*.test.mjs` | exit 0; 4698 passed / 0 failed |

BLOCKED / unrun: render-level proof for the Team Ops controls (no section render harness; source pins only); runtime verification of SWM-1/SWM-2/SWM-5/SWM-15 (source-verified HOLD by an independent verifier, tests unrun); host SWM-3/4/6/8/9/10/11/12 and SWM-14 gates were still in flight at this entry and are recorded in `.superpowers/sdd/PHOENIX_SUBAGENTS_SWARM_ARCHITECTURE_PLAN/progress.md`.

## 2026-12-19 (later) - subagents/swarms consolidation: lead re-gates

Same tree policy as the entry above (`fd7f4137` + local lane diffs; HEAD moved to `0bf2b4a5` during the round). Cargo serialized through the slot wrapper (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`, sccache); DB-backed runs through `Run-IsolatedDbTests.ps1` (external store on 127.0.0.1:18000).

| Gate | Command | Result |
|---|---|---|
| Host supervisor unit | `cargo test -p phoenix-api-company-workforce --lib supervisor_tests -j 1` | 1 passed / 0 failed (36 filtered) - `terminal_task_states_follow_the_transition_table` |
| Host/workforce lib | `cargo test -p phoenix-api-company-workforce --lib -j 1` | exit 0; 44 passed / 0 failed (pins for SWM-3, SWM-4, SWM-6 leader, SWM-8, SWM-9, SWM-10, SWM-11, SWM-12, LIF3-6, ERR-1, ERR-7, TRU-3, RT-10, CTR7-3 included) |
| Supervisor + harness pins | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-api --test subagent_swarm_batch_harness --test swarm_supervisor_integration -j 1` | harness 1 passed / 0 failed (93.50s); supervisor 9 passed / 0 failed (119.20s) |
| Batch lane | `cargo test -p phoenix-api-collaboration --lib subagent_batches -j 1` | exit 0; 28 passed / 0 failed (SWM-13, LIF4-2 remainder) |
| Batch repository | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-storage-work-repos --lib batch_repository -j 1` | test result ok; 6 passed / 0 failed (LIF3-14 regression pins; no production change - already fixed at HEAD) |
| SWM-14 delegation batch | `cargo test -p phoenix-agent --lib batch -j 1` | 10 passed / 1 failed; the 4 batch-output pins are green, the failure is `multi_call_batches_run_safe_calls_and_defer_the_rest_when_one_parks`, a DB-backed test run without the isolated store (unrelated, unrun there) |
| Next-wave frontend | `node --test` on 5 subagent/swarm unit files | exit 0; 49 passed / 0 failed |

Notes: several outer PowerShell pipelines report exit 1 because cargo's "Blocking waiting for file lock" stderr line becomes a NativeCommandError record in PowerShell 5.1; every row above quotes the test runner's own result line instead. Clippy `-D warnings` remains RED on pre-existing debt (11 `too_many_arguments` in `phoenix-storage-facade`; ~70 ratchet warnings in `phoenix-api-company-workforce`), not introduced by this scope. BLOCKED: the DB-backed workforce integration test; render-level proof for the Team Ops/Subagents UI; an SWM-2 route-level RBAC test. Docs updated: `docs/architecture/MULTI_AGENT.md` ("Subagent and swarm pool rules").

### 2026-12-21 addendum - the blocked items above were later resolved

| Gate | Command | Result |
|---|---|---|
| Combined integration (final) | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-api --test subagent_swarm_batch_harness --test swarm_supervisor_integration -j 1` | harness 1 passed / 0 failed (78.64s); supervisor 10 passed / 0 failed (139.51s) - SWM-1 included |
| SWM-2 route-level RBAC | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-api --test delegation_backend_rbac -j 1` | 1 passed / 0 failed - viewer 403, owner 200 with real AuthService bearer sessions |
| LIF4-4 read-no-spawn | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-api --test batch_reads_do_not_spawn -j 1` | 1 passed / 0 failed - a queued batch's pending item stays pending across the three read routes |
| Team Ops render proof | `bun run test:vitest tests/render/teamops-render.test.tsx` | exit 0; 7 passed - UX6-5/7/15, UX4-10/11 at the render layer |
| TRU4 blackboard render proof | `bun run test:vitest tests/render/teamops-blackboard-render.test.tsx` | exit 0; 4 passed - TRU4-2/TRU4-4 |
| Subagent liveness UI | `node --test tests/unit/subagents-liveness-mapper.test.mjs`; `bunx vitest run tests/render/swarm-run-board-gap.test.tsx` | 6 passed / 0 failed; 2 passed / 0 failed |
| Host unit suite (final) | `cargo test -p phoenix-api-company-workforce --lib -j 1` | 67 passed / 0 failed |
| Schema suite | `cargo test -p phoenix-storage-schema --lib -j 1` | 45 passed / 0 failed (0122 wired; stale pins repaired) |
| Batch repository | `Run-IsolatedDbTests.ps1` -> `cargo test -p phoenix-storage-work-repos --lib batch_repository -j 1` | 8 passed / 0 failed (cancelled counter + LIF3-14 pins) |

Also: `/api/swarms` no longer fans out per row (PERF-8 pin `a_swarm_page_reads_each_shared_goal_once` 1 passed); the duplicate subagent-id guard answers Conflict; migration 0122 adds the batch `cancelled` counter; `workforce.rs` and `company_workforce.rs` Clippy findings were reduced to zero in the owned files (ratchet lints fixed at the cause, no suppressions). Still BLOCKED: the DB-backed `tests/crates/phoenix-api/workforce.rs` target, and rendered proof for controls that have no mountable component.

## 2026-12-22 stability campaign checkpoint

Candidate revision at discovery: `06d4ab22b569ba6b9d17842aeaa407648299c8c7`.
Concurrent application edits observed and preserved are in
`config/catalogs/voice_models.json`,
`crates/hosts/phoenix-api-parity-rest/src/office.rs`,
`crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`,
`crates/hosts/phoenix-cli/src/server/serve.rs`,
`crates/hosts/phoenix-host-composition/src/lib.rs`,
`crates/plugins/tools/phoenix-multimodal/src/audio.rs` and
`crates/plugins/tools/phoenix-tools/src/lib.rs`. Their ownership and
verification are not established in this campaign. This campaign also changed
`crates/platform/runtime/phoenix-utils/src/concurrency/pools.rs` to return typed
errors instead of panicking when worker permits or blocking-task joins fail;
its tests have not run.

| Check | Command and environment | Result |
|---|---|---|
| Chat stream, replay and restore unit tests | `node --test --test-concurrency=1 frontend/tests/unit/chat-stream.test.mjs frontend/tests/unit/chat-run-replay.test.mjs frontend/tests/unit/chat-restore.test.mjs`; Node 24.21.0 | exit 0; 28 passed / 0 failed. Advisory for this checkout because `config/versions.json` pins Node 26.15.1. |
| Provider stream test process observed from an earlier session | `cargo nextest run -p phoenix-ai-providers --locked -j 1`; test child was built before candidate revision above | INCONCLUSIVE. `providers::anthropic::stream_tests::stream_events_snapshot_current_content` stayed alive from 12:41 to 20:31 local time, with negligible CPU and only an unaccepted loopback listener. The child was stopped after recording process identity; the parent runner then exited. Its command exit code was not captured. This is not a result for the candidate revision. |
| Later overlapping provider run observed during this campaign | `cargo nextest run -p phoenix-ai-providers --locked -j 1 --no-fail-fast`; process started at 20:32 local time | INCONCLUSIVE. The stale pre-candidate child had negligible CPU and only a listening loopback socket, with no accepted client connection. After recording identity and state, the child and its exact Cargo/nextest runner were stopped with user authorization. The command's exit code was not captured; this is not a test result. |
| Overlapping targeted workspace check | `cargo check -p phoenix-multimodal -p phoenix-tools -p phoenix-api-parity-rest -p phoenix-api -p phoenix-cli --locked -j 1`; observed starts at 20:45 and 20:54 local time | IN PROGRESS at last observation for the second run; its output and exit code are unavailable. It belongs to another process tree and is not counted as verification. |
| Independent provider discovery/build | `cargo nextest list -p phoenix-ai-providers --locked`, which spawned `cargo test --no-run --message-format=json-render-diagnostics --package=phoenix-ai-providers --locked` | IN PROGRESS at last observation. The user asked to leave this process tree running. Available RAM fell to about 170 MB while it overlapped the targeted check; no campaign Cargo command was started. |
| Workspace formatting | `CARGO_TARGET_DIR=C:\phx-t; cargo fmt --all -- --check` | exit 1; 1,967 formatting diff headers. No mass formatting was applied to concurrent edits. |
| Rust integrity ratchet | `node scripts/integrity/check-integrity.mjs` | exit 1; 73 unsafe occurrences vs baseline 71, and 106 allow/expect attributes vs baseline 81. The worker-pool edit removed five `#[expect]` attributes and four `.expect()` calls from its file, but the workspace ratchet remains over baseline. |
| Rust lint-inheritance ratchet | `node scripts/qa/rust-strictness-ratchet.mjs` | exit 0; 175 members, 34 lint inheritors, 141 non-inheritors, 5 missing-forbid crates, 8 crates with unsafe, 76 unsafe sites. This script result does not override the failing integrity ratchet. |
| Current-revision Rust stability and workspace gates launched by this campaign | NOT RUN | An earlier snapshot showed about 159 MB free and 0.45 GB available RAM. A later snapshot showed about 127 GB free, then 86–170 MB available RAM while independent Cargo processes were active. No build cache was deleted and no additional Cargo command was started. |
| Gateway and database journeys | NOT RUN | The installed Phoenix service and production store were present. The isolated-store listener was already occupied. Neither endpoint was used by this campaign. |
| F04 no-op graph and memory changefeed poll removal | Static source/schema search; `git diff --check` | IMPLEMENTED, NOT VERIFIED. `git diff --check` exit 0. The server no longer schedules or joins graph or memory workers whose callbacks discarded batches and advanced cursors; migration 0109 has no changefeed on `graph_entity` and no durable `graph_edge` table definition. Community detection still has plugin and maintenance callers. The memory consumer effect/full-pass contract remains open. `cargo check -p phoenix-cli --locked -j 1` remains unrun for this slice. |
| Realtime speech failure log redaction | Static source review; `git diff --check` | IMPLEMENTED, NOT VERIFIED. Both websocket transcription failure paths now log only engine and direction, not the error string that can include remote response text. The generic client failure detail remains available. API crate verification has not run for this slice. |
| Speech response and temp-file resource hardening | `rustfmt --edition 2024 --check crates/plugins/tools/phoenix-multimodal/src/audio.rs`; `git diff --check` | IMPLEMENTED, NOT VERIFIED. Focused formatter exit 0 and whitespace exit 0. Remote success bodies accumulate at most 32 MiB; error bodies at most 16 KiB; local WAV reads stop at 32 MiB plus one byte; temporary WAV cleanup runs from a drop guard. Buffer-limit, local-read-limit and temp cleanup regressions are present but not run. |
| Provider stream test, latest process snapshot | `cargo nextest run -p phoenix-ai-providers --locked -j 1 --no-fail-fast`; pre-candidate test binary | INCONCLUSIVE and still running. Child PID 5908 is in `providers::anthropic::stream_tests::stream_events_snapshot_current_content`; at about 21:30 local it had 0 CPU seconds, about 0.7 MB working set and one listening loopback socket with no accepted connection. No exit code or test summary is available. Leave the process untouched; do not count it as candidate evidence. |
| Shared Cargo pressure, latest snapshot | Provider nextest and Phoenix CLI check; speech/multimodal test tree no longer visible | BLOCKED for this campaign. These jobs are using or waiting for `C:\phx-t`; about 227 MB RAM was free at the latest snapshot. The speech test output/exit code and active tree outputs/exits were not recovered. Start no additional Cargo command until the shared jobs finish. |

The provider stall is a reproduction lead, not a confirmed code defect: the pre-candidate test binary has a local fixture listening but no accepted connection. Rebuild and rerun the exact test on the candidate revision with the CI nextest profile before filing or closing a provider defect.

### 2026-12-22 continuation — working-tree fixes

Candidate base: `06d4ab22b569ba6b9d17842aeaa407648299c8c7`; the checks below ran
against local changes on that base, not a rebuilt Phoenix artifact.

| Check | Command | Result |
|---|---|---|
| Bot liveness, task counters and strip layout | `node --test tests/unit/bot-liveness-honesty.test.mjs tests/unit/bot-task-stats-honesty.test.mjs tests/unit/fleet-strip-layout.test.mjs` (from `frontend`) | exit 0; 33 passed / 0 failed |
| Workflow approval client contract | `node --test tests/unit/workflows.test.mjs` (from `frontend`) | exit 0; 27 passed / 0 failed |
| Frontend TypeScript | `bun run typecheck` (from `frontend`) | exit 0 (`tsc --noEmit`) |
| Focused Rust formatting | `rustfmt --edition 2021 --check crates/hosts/phoenix-api-execution/src/execution/workflow_approvals.rs crates/hosts/phoenix-api-execution/src/execution/workflows.rs crates/hosts/phoenix-api/tests/workflow_approval_integration.rs` | exit 0 |
| Whitespace integrity | `git diff --check` | exit 0 |
| Combined targeted frontend regressions | `node --test tests/unit/bot-liveness-honesty.test.mjs tests/unit/bot-task-stats-honesty.test.mjs tests/unit/fleet-strip-layout.test.mjs tests/unit/workflows.test.mjs` (from `frontend`) | exit 0; 60 passed / 0 failed |
| Final frontend typecheck after workflow wiring | `bun run typecheck` (from `frontend`) | exit 0 (`tsc --noEmit`) |
| Provider, approval and speech Cargo regressions | Current-tree Cargo commands | NOT RUN. The pre-candidate provider nextest tree, API parity test tree, and separate `phoenix-utils` check and Clippy trees were active; about 228 MB RAM was free. No active process is counted as verification. |

F03 route integration cases for omitted/malformed approval revisions and failed
event reads are added but unrun. No live workflow approval, browser-width, real
provider, stability soak or packaged-artifact journey was performed.

### 2026-12-22 continuation — workflow storage failure paths

Candidate base: `06d4ab22b569ba6b9d17842aeaa407648299c8c7`; source changes are
uncommitted and the API binary was not rebuilt.

| Check | Command | Result |
|---|---|---|
| Workflow source format | `rustfmt --edition 2021 --check crates/hosts/phoenix-api-execution/src/execution/workflows.rs crates/hosts/phoenix-api/tests/workflow_approval_integration.rs` | exit 0 |
| Whitespace integrity | `git diff --check` | exit 0 |
| Workflow storage failure regressions | `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --locked -p phoenix-api --test workflow_approval_integration -j 1'` | NOT RUN. Cargo slots are occupied by a provider nextest tree and a `cargo check -p phoenix-cli --no-default-features --locked -j 1` tree. No test count or runtime result is claimed. |

The API now preserves 404 for confirmed absence and reports repository errors as
500 across workflow/plan/run/trigger reads. Plan creation does not proceed when
version discovery fails and returns conflict at `i64::MAX`. Run mutations reject
malformed stored results/signals instead of replacing them with empty values;
workflow, plan, run, event, trigger and quarantine serializers return a server
error for malformed stored JSON instead of serializing it as `null`; event append failures are
visible to callers; signal counts count items.
Twelve route-level regression tests cover workflow reads, plan listing, plan
version exhaustion, uniqueness conflict mapping and bounded retry after a
concurrent version insert, both plan-diff reads, trigger reads, malformed
persisted workflow/plan/run JSON across reads and run mutations, event-append
failure and the signal count. Two unit tests
cover typed conflict and ordinary storage error classification. These tests
remain unrun. The migration defines a unique index and plan creation retries
after a conflict, but the migrated schema and concurrent route behavior remain
unverified. The concurrent Cargo commands are not evidence for this candidate.

## 2026-12-22 - startup recovery (worktree `startup-perf`; historical report)

Revision reported by the worktree: `a540789e` plus uncommitted startup-recovery changes. Its report describes a release build deployed to `C:\ProgramData\phoenix\bin\phoenix.exe`, using the external SurrealDB service and gateway on `127.0.0.1:8181`. This integration session did not repeat or independently verify the live deployment or database operation.

| Case | Worktree-reported result | Evidence |
|---|---|---|
| C2 warm service restart to `/api/ready` 200 | PASS against the 10 s target | 5 runs: 9433, 7930, 7305, 5702, 7180 ms; median 7305 ms, including about 3.4 s CLI config load |
| C1 datastore process loss to gateway ready | FAIL against the 30 s target | 5 runs: 46.9, 66.5, 57.5, 55.8, 58.9 s; median 57.5 s. The worktree attributed this to a one-minute scheduled-task interval. |
| G1 boot task | PASS for an on-demand task run; reboot not tested | The worktree reports `com.phoenix.store` registered as SYSTEM/Highest with an ONSTART trigger and unlimited execution time; SurrealDB became healthy 2 s after the run. |
| Migration-101 checksum reconciliation | Reported PASS after operator approval | The worktree reports a backup, then checksum reconciliation and verification. This integration session did not access the live store. |

The same worktree reported CLI no-default-features exit 0; workspace check failing on an untouched `phoenix-utils` deprecation; Clippy failing on three findings in untouched `phoenix-mcp-tasks`; rustdoc blocked because the pinned toolchain had no rustdoc; and `phoenix-supervisor` isolated tests at 81/81. It classified the remaining CLI and SurrealDB engine database failures as pre-existing/environmental. These results apply only to that reported worktree revision and are not evidence for the integrated revision.

### 2026-12-23 F02 unique plan-version conflict follow-up

Candidate base `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus the existing shared
worktree changes. This follow-up updates workflow storage error classification
and plan creation's response for unique-index conflicts.

| Check | Command | Result |
|---|---|---|
| Edited Rust formatting | `rustfmt --edition 2024 --check crates/platform/storage/phoenix-storage-work-repos/src/repositories/workflow_repository.rs crates/platform/storage/phoenix-surreal-engine/src/error.rs crates/hosts/phoenix-api-execution/src/execution/workflows.rs crates/hosts/phoenix-api/tests/workflow_approval_integration.rs` | exit 0 after formatting. |
| Whitespace integrity | `git diff --check` | exit 0. |
| Storage conflict unit regressions | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-storage-work-repos --lib tests::workflow_storage_errors --locked -j 1` | NOT RUN. The active Cargo trees occupy the shared Cargo run. |
| Workflow API isolated route regressions | `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --locked -p phoenix-api --test workflow_approval_integration -j 1'` | NOT RUN. The active Cargo trees occupy the shared Cargo run. |

### 2026-12-23 stability continuation — worker pool, event-stream wedge, provider stall

Candidate base `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus local changes;
all Rust runs below used `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`, one at a time.
The long-running provider test tree left over from the earlier session was
stopped with user authorization after preserving its identity and state.

| Check | Command | Result |
|---|---|---|
| Worker pool regressions | `cargo test -p phoenix-utils --lib concurrency::pools -j 1 --locked` | exit 0; 4 passed / 0 failed (26 filtered out, so the filter selected tests) |
| Worker pool Clippy | `cargo clippy -p phoenix-utils --all-targets --locked -j 1 -- -D warnings` | exit 0; only the pre-existing Cargo manifest warning `unused dependency parking_lot` |
| Worker pool strict check | `CARGO_BUILD_WARNINGS=deny cargo check -p phoenix-utils --all-targets --locked -j 1` | exit 101, BLOCKED by that pre-existing manifest warning. Removing the unused dependency forces a `Cargo.lock` update (integrator-owned), so the manifest was left unchanged. |
| Event-stream wedge regressions | `cargo test -p phoenix-ai-types --lib event_stream -j 1 --locked` | exit 0; 6 passed / 0 failed (15 filtered out). Three new tests cover last-writer drop, one-of-two writer drop and `result()` after writer drop. |
| Event-stream Clippy | `cargo clippy -p phoenix-ai-types --all-targets --locked -j 1 -- -D warnings` | exit 0; only the pre-existing manifest warning `unused dependency phoenix-provider-types` |
| Provider consumer compile | `cargo check -p phoenix-ai-providers --all-targets --locked -j 1`; `cargo check -p phoenix-agent-ai --lib --locked -j 1` | both exit 0 (agent-ai finished in 4m 25s) |
| Edited-file format and whitespace | `rustfmt --edition 2021 --check` on `event_stream.rs`; `rustfmt --edition 2024 --check` on `pools.rs`; `git diff --check` | all exit 0 |
| Provider stream family, timeout-bounded rerun | `cargo nextest run -p phoenix-ai-providers --locked -j 1 --no-fail-fast -E 'test(providers::anthropic::stream_tests)' --config-file <%TEMP%\opencode\nextest-timeout.toml>` (slow-timeout 30 s, terminate-after 2) | exit 100; 3 run, 0 passed, 1 failed, 2 timed out, 251 skipped. `stream_events_snapshot_current_content` now FAILS in 0.042 s (before the fix it never terminated); the two `wire_*` tests time out at 60 s waiting for a mock-server connection that never arrives. |

Root cause proven from captured stderr: the provider client task panics at
`reqwest-0.13.5/src/async_impl/client.rs:2501` with "No rustls crypto provider
is configured". The old `AssistantMessageEventWriter` had no `Drop` behavior, so
after the producer task panicked the reader waited forever. The fix in
`crates/plugins/agents/phoenix-ai-types/src/event_stream.rs` counts live writer
handles, ends the stream and wakes consumers when the last one drops, and makes
`result()` return a degraded empty message instead of hanging (also removing an
`expect`).

The provider tests themselves still cannot pass: they need a process-level
rustls provider, and `phoenix_utils::rustls_provider::ensure_rustls_crypto_provider()`
is not reachable from `phoenix-ai-providers` without a manifest/`Cargo.lock`
change; the only public constructor `rustls::crypto::ring::default_provider()`
is deprecated and a new `#[expect]` is forbidden. This needs an integrator
decision. The identical latent writer-drop behavior exists in
`phoenix-provider-contracts::events`; the bridge at
`phoenix-agent-ai/src/canonical_bridge.rs` does call `end(None)`, so that path did
not reproduce.

### 2026-12-23 stability continuation 2 — canonical stream, intake, stale env test

| Check | Command | Result |
|---|---|---|
| Canonical event-stream regressions | `cargo test -p phoenix-provider-contracts --lib events -j 1 --locked` | exit 0; 9 passed / 0 failed (297 filtered; 3 new writer-drop regressions) |
| Canonical crate Clippy | `cargo clippy -p phoenix-provider-contracts --all-targets --locked -j 1 -- -D warnings` | exit 0 after rewriting one new assertion to satisfy the pedantic `assert_is_empty` lint; only the pre-existing manifest warning `unused dependency async-stream` |
| Canonical crate full lib suite | `cargo test -p phoenix-provider-contracts --lib -j 1 --locked` | exit 101; 286 passed / 20 failed. All 20 failures are pre-existing and outside `events` (`base`, `canonical`, `cost`, `images`, `model`) |
| `phoenix-ai-types` full lib suite | `cargo test -p phoenix-ai-types --lib -j 1 --locked` | exit 0; 21 passed / 0 failed after correcting a stale env-order expectation (`ANTHROPIC_API_KEY` is intentionally first per `config/providers.toml`; the legacy OAuth alias follows) |
| `phoenix-utils` full lib suite | `cargo test -p phoenix-utils --lib -j 1 --locked` | exit 0; 31 passed / 0 failed |
| Task intake zero-interval regression | `cargo test -p phoenix-utils --lib concurrency::intake -j 1 --locked` | exit 0; 1 passed / 0 failed (30 filtered) |
| Edited-file format and whitespace | `rustfmt --check` on `events.rs`, `intake.rs`, `env_api_keys.rs`; `git diff --check` | all exit 0 |

### 2026-12-23 ACP cancellation correction — implementation pending verification

Candidate base: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared local
changes. The static route trace found that `PhoenixBackend::cancel` discarded a
valid session ID and `prompt` used the non-cancellable agent stream API.

| Check | Command | Result |
|---|---|---|
| Focused formatting | `rustfmt --edition 2024 --check crates/hosts/phoenix-cli/src/server/acp.rs` | exit 0 |
| Whitespace integrity | `git diff --check` | exit 0 |
| ACP cancellation regressions | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-cli --no-default-features --bin phoenix server::acp::tests:: -j 1` | Interrupted with Ctrl+C, exit 1, before test discovery. Cargo had reported a package-cache lock and another storage test plus skills check/Clippy trees were active. No compile or test result is claimed. |

The current code tracks cancellation per ACP session, cancels the prior turn
when a replacement prompt starts, and cancels/cleans up work when its event
stream is dropped. Three pure unit regressions were added. The ACP
`permission_request` helper remains unused and is a separate open F01 item.

### 2026-12-23 Scheduled-agent shutdown cancellation — implementation pending verification

Candidate base: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared local
changes. Static caller tracing found that `CronScheduler::run` awaited a full
tick after checking shutdown only at the ticker boundary, and active agent
turns did not receive the scheduler's cancellation token. The existing
configured-model override and store owner scoping were verified in the current
implementation.

| Check | Command | Result |
|---|---|---|
| Focused formatting | `rustfmt --edition 2024 --check crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs` | exit 0 |
| Whitespace integrity | `git diff --check` | exit 0 |
| Scheduler regressions and compile | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-orchestrator --lib scheduler::tests:: -j 1` | Not run; independent shared Cargo processes are active. No Rust compile or test result is claimed. |

The scheduler now propagates shutdown cancellation through active turns and
records interruption. Added pure shutdown, timeout, completion, error, and
missing-terminal regressions; no Cargo test count is available yet.

### 2026-12-23 Harness stability and CLI usage accounting — pending verification

Static caller tracing found that the Phoenix harness ignored its per-run
timeout, used a non-cancellable stream, and returned successful rollout results
after agent stream errors or an unexpected channel close. Workspace file walk
and `files.json` serialization failures were also discarded. The harness now
uses a cancellable turn with a drop guard, enforces its request timeout,
requires a terminal completion event, and propagates errors. Pure terminal and
cancellation guard regressions were added.

Active CLI automation, harness/proposer/judge/selector, evolution, and memory
model paths built routers without `StoreUsageSink`; they now use Phoenix's
existing usage sink and external store. Evolution/memory CLI config loading
now preserves malformed-config failures instead of substituting defaults.

| Check | Command | Result |
|---|---|---|
| Focused formatting | `rustfmt --edition 2024 --check` on `scheduler.rs`, `phoenix-harness/src/substrate/phoenix.rs`, `cognitive/harness.rs`, `cognitive/evolution.rs`, `cognitive/memory.rs`, and `governance/automations.rs` | exit 0 |
| Whitespace integrity | `git diff --check` | exit 0 |
| Orchestrator regressions | `powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --locked -p phoenix-orchestrator --lib scheduler::tests:: -j 1'` | Not run; shared Cargo processes are active. |
| Harness regressions | `powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --locked -p phoenix-harness --lib substrate::phoenix::tests:: -j 1'` | Not run; shared Cargo processes are active. |
| CLI feature check | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-cli --no-default-features --locked -j 1` | Not run; shared Cargo processes are active. |

No Rust compilation, test count, CLI provider journey, or usage persistence
journey is claimed for these working-tree changes.

### 2026-12-23 ACP cancelled-terminal and TLS helper follow-up

Candidate base: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared local
changes. ACP cancellation previously emitted a failure and then a cancelled
completion for the same cancelled agent error. The mapper now emits only the
cancelled completion, with a regression asserting exactly one terminal event.

| Check | Command | Result |
|---|---|---|
| ACP formatting | `rustfmt --edition 2024 crates/hosts/phoenix-cli/src/server/acp.rs` | exit 0 |
| ACP whitespace | `git diff --check -- crates/hosts/phoenix-cli/src/server/acp.rs` | exit 0 |
| First dependent check | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-harness --lib --offline -j 1` | exit 101: model catalog called `.and_then` on `ClientBuilder` |
| Recheck after caller adjustment | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-harness --lib --offline -j 1` | exit 101: compiler still saw the old infallible helper signature |
| TLS helper crate check | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-ai-utils --lib --offline --locked -j 1 -vv` | exit 0 |
| Provider facade check | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-agent-ai --lib --offline --locked -j 1` | exit 0 |
| Model catalog check | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-models --lib --offline --locked -j 1` | exit 0; caller/helper API mismatch no longer reproduces |
| ACP and Phoenix package regressions | targeted `cargo test` commands | Not run; shared `phoenix-documents` Clippy/check jobs are active. |

The helper, provider facade and model catalog all compile with the fallible
builder API. No ACP/scheduler/harness Rust test count or broader workspace
result is claimed; an independent `phoenix-documents` Clippy/check pair became
active before targeted tests could start.

### 2026-12-23 Stability, app-server framing and web configuration — pending verification

Candidate revision: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared local
changes. Profile: local pure/unit regressions; no live provider or production
data was used. Static review fixed these cases:

- App-server JSONL request frames are capped at 1 MiB. Oversized client input
  closes that connection while daemon mode continues accepting clients.
- Bot structured-result encoding failures now surface as errors and ask the
  caller to reread state before retrying a possibly completed mutation.
- Enabled live-web client initialization failures now propagate through tool
  registry construction. Unknown configured web provider/mode strings now
  fail instead of broadening an unset provider selection to all providers.
  Ordinary search now rejects a requested provider outside the configured
  provider list instead of overriding that list.

| Check | Command | Result |
|---|---|---|
| Focused format checks | `rustfmt --edition 2024 --check` on app-server, ACP server, dynamic tools, Phoenix agent, and Phoenix web config sources | exit 0 for each |
| Whitespace check | `git diff --check` | exit 0 |
| Bot crate format traversal | `rustfmt --edition 2024 --check crates/plugins/work/phoenix-bot/src/lib.rs` | exit 1; reports formatting differences only in untouched child modules |
| Tools crate format traversal | `rustfmt --edition 2024 --check crates/plugins/tools/phoenix-tools/src/lib.rs` | exit 1; reports existing root/child formatting differences outside the edited helper and regression |
| Rust regressions and package checks | Cargo tests/checks for app-server, bot, tools and web changes | Not run; an independent `cargo test -p phoenix-ticket-worker -j 1` tree is still active (PID 2056, test child PID 21968). No compile result or test count is claimed. |

Latest process snapshot: about 417 MB free physical memory. Keep Cargo serialized;
after the active tree exits, run the new regressions and the affected package
checks one command at a time with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 ACP transport framing and cancellation — pending verification

Candidate revision: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared local
changes. Case: F01 ACP prompt/approval transport. Profile: protocol unit tests
over a synthetic duplex stream; no datastore or provider is involved. Source
trace found that the serial input loop awaited each prompt, preventing it from
reading a permission response or `session/cancel`. Its size check also ran
after an unbounded `lines()` read.

- Added bounded `LinesCodec` input with the existing 8 MiB frame limit.
- Prompt handlers now run concurrently up to the existing configured
  `orchestrator.max_concurrency`; excess requests get an explicit refusal.
- Prompt cancellation is registered before scheduling. Permission and
  elicitation waits select cancellation and clean up the pending request.
- Added regressions for a permission reply while waiting, overload refusal,
  cancellation during approval, immediate cancel before the task is polled,
  zero concurrency and recovery after an oversized frame. A server regression
  also verifies that a `Completed` event ends a prompt when its backend stream
  remains open.

| Check | Command | Result |
|---|---|---|
| Focused formatting | `rustfmt --edition 2024 --check crates/plugins/protocols/phoenix-acp/src/server.rs crates/plugins/protocols/phoenix-acp/src/transport.rs crates/hosts/phoenix-cli/src/server/acp.rs` | exit 0 |
| Whitespace | `git diff --check` | exit 0 |
| ACP crate unit tests | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-acp -j 1` | 51 unit tests passed, 0 failed, 0 ignored. Overall exit 1 because pinned Rust 1.100.1 has no `rustdoc.exe`; doctests did not run. `rustup component add --toolchain 1.100.1-x86_64-pc-windows-msvc rustc` also exited 1 because the existing `bin/rustc.exe` conflicts. |
| CLI ACP integration | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-cli --no-default-features --bin phoenix server::acp::tests:: -j 1` | Not run; the ACP package unit tests passed, but full package completion is blocked by missing rustdoc and shared Cargo jobs. |
| Phoenix toolset regressions | `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-tools --lib toolset -j 1` and the new unselected-call regression | Not run; source changes cover direct invocation plus deferred search/describe/call and remain unverified. |

The ACP unit-test portion passed, but no doctest or CLI integration result is
claimed. The pinned toolchain's missing rustdoc component could not be added
because rustup detected a conflict with the existing rustc binary. Shared Cargo
checks/tests continue to start independently; leave those trees untouched and
run each remaining Phoenix gate only when the Cargo slot is clear.

### 2026-12-23 Toolset catalogue and browser stability — pending Cargo verification

Candidate revision: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` plus shared
worktree edits. These are source-level defect fixes with local regression
coverage; no external provider or production data was used.

- Code Mode derives its catalogue from the active toolset selection, so
  selected-out tools are not disclosed through the list/details surface.
- Chromium discovery uses the raw client only for the generated local target,
  caps and validates the response, validates the returned CDP endpoint, and
  applies one deadline to command send and response. Browser profiles are
  unique and cleaned up through a drop guard. Chrome now allocates its own
  debugging port and Phoenix reads it from `DevToolsActivePort`, eliminating
  the gap between releasing a selected port and Chrome binding it.
- Added tests for Code Mode selection, local target discovery, endpoint
  validation, port-file parsing, command deadlines and profile
  uniqueness/cleanup.

| Check | Command | Result |
|---|---|---|
| Browser formatting | `rustfmt --edition 2024 --check crates/hosts/phoenix-web/src/browser.rs` | exit 0 |
| Changed-file whitespace | `git diff --check -- crates/hosts/phoenix-web/src/browser.rs crates/plugins/tools/phoenix-tools/src/lib.rs` | exit 0 |
| Rust regressions and package checks | Cargo tests/checks for `phoenix-web` and `phoenix-tools` | Not run; independent API execution, proactive/ticket-worker and isolated supervisor Cargo trees are active. No test count or compile result is claimed. |

The next verification commands are recorded in `PHOENIX_AGENT_HANDOFF.md`.
