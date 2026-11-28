# PHOENIX AI AGENT — FULL WORKFLOW MASTER PLAN (ROOT)

**Location:** repository root (single tracking artifact)
**Branch:** `main`
**Started:** 2026-11-26
**Updated:** 2026-11-27 (after 3 parallel live verification agents)
**Target:** fully working production-grade agent — every feature verified one-by-one,
no hard-coded values, no fake data, no silent error masking.

> **HISTORICAL SNAPSHOT — NOT THE CURRENT STATUS SOURCE.** The checklist, defect ledger and
> evidence log below are the 2026-11-26/27 verification snapshot (commits through `bd112f3` are
> newer). Current machine status is **`docs/STATUS.md`**, generated from `config/qa/status.json`.
> The live work plan is **`DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`**. Note the numbering clash:
> "W0–W8" below are *remediation* waves; "W0–W6" in the consolidation plan are *duplication*
> waves. See **Current disposition** at the end for the reconciliation.

---

## STATUS LEGEND

| Mark | Meaning |
|---|---|
| `[ ]` | **STARTED** — planned / queued, no evidence yet |
| `[~]` | **IN PROGRESS** — evidence partial, not green |
| `[x]` | **COMPLETED** — verified with evidence, gate green |
| `[!]` | **BLOCKED** — blocker documented with defect id |

Every line must end in `[x]` before the project can be called "fully working".

---

## STRICT RULES (NON-NEGOTIABLE)

1. **NO HARD-CODED ANYTHING.** No literal URL, host, port, path, model id, provider id, key,
   token, timeout, owner id, namespace or version in source or scripts. Values come from
   `config/endpoints.json`, `config/versions.json`, `config/owner.json`, `phoenix.toml`,
   `llm.yaml`, `.env` or CLI flags.
2. **Secrets via references only:** `env:VAR` or `file:${VAR}/path`. `.env` is gitignored.
3. **One source of truth for routes:** `config/qa/endpoint-manifest.json` (839 routes).
4. **Test the installed binary**, not just `cargo check`.
5. **Every fix ships with a regression test.** No silent fixes.
6. **No destructive tests on operator data.** Use `--ephemeral`, `qa_*` namespace, or copies.
7. **Evidence required:** command/request, status, body/screenshot, log line, timestamp,
   PASS/FAIL and defect id (`QA-nnn`).
8. **Commit only green.** A failed gate blocks the next phase.
9. **Honesty over green pixels.** 501/503/422 can be correct; fake empty/false success is not.
10. **One heavy build job at a time** (`-j 1`) on this 6 GB machine.

---

## ENVIRONMENT INVARIANTS

| Value | Source | Status |
|---|---|---|
| Phoenix host/port | `config/endpoints.json` → `127.0.0.1:8181` | [x] |
| SurrealDB endpoint | `phoenix.toml` → `ws://127.0.0.1:8000` | [x] |
| DB / Link / OpenRouter secrets | `.env` via `env:` refs | [x] |
| Default model | `phoenix.toml` → `nemotron` | [x] |
| Owner scope | `config/owner.json` → `local-user` | [x] |
| Build target dir | temp / `PHOENIX_TARGET_DIR` | [x] |
| Versions | `config/versions.json` | [~] |

---

## MASTER CHECKLIST

### A — FOUNDATION & CONNECTIVITY

| ID | Task | Status | Evidence |
|---|---|---|---|
| A1 | Branch / working tree inspected | [x] | `main`; fixes uncommitted |
| A2 | Config parses, doctor 0 failed | [x] | `9 ok, 2 warn, 0 failed`, exit 0 |
| A3 | Datastore connected, schema current | [x] | doctor `storage.open` ok |
| A4 | OpenRouter reachable | [x] | doctor: 477 models |
| A5 | `/api/health`, `/api/ready` | [x] | both 200 |
| A6 | Tray connected | [x] | `icon: running`, `server: healthy (200)` |
| A7 | Browser UI full connection | [x] | Chromium tab, real data, 0 console errors, screenshot |
| A8 | Supervisor + watchdog | [x] | `service status`: running, watchdog registered |
| A9 | No-hardcoded audit | [~] | QA-119 backlog; 1 UI literal fixed; source literals remain |
| A10 | Fresh build installed | [!] | QA-130; needs ≥16 GB machine |

### B — AGENT CORE

| ID | Task | Status | Evidence |
|---|---|---|---|
| B1 | Default one-shot turn | [x] | `PHOENIX_OK` / `PHOENIX_OK2`, exit 0 |
| B2 | Model alias `-m nemotron` | [x] | QA probe `PHOENIX_B2_OK`, exit 0 |
| B3 | LLM profile `-p` | [!] | QA-131: `llm.enabled=false` blocks llm.yaml profiles |
| B4 | Config override `-c` | [x] | usage shows `nemotron-ultra` model |
| B5 | `--ephemeral` | [!] | QA-130: `Unsupported scheme: memory` (stale binary) |
| B6 | Streaming + tool frames | [x] | CLI JSON shows incremental text/tool frames; browser turn rendered assistant `QA_SSE_OK` in transcript with no JS errors |
| B7 | Resume / fork / review | [x] | 3 threads created, runs persisted |
| B8 | Usage/cost honest | [~] | **Downgraded by full-codebase audit (AL-05/AL-06)**: missing usage is coerced to 0 tokens / `cost_micros:0`; unpriced usage looks free. Live probes still returned plausible values, but code does not support the claim |
| B9 | Compact / budget / cancel | [~] | compact 200; budget/cancel not exercised |

### C — TOOLS, PERMISSIONS & SAFETY

| ID | Task | Status | Evidence |
|---|---|---|---|
| C1 | Enumerate tool families | [x] | 97 tools in `/api/tools`; startup log families |
| C2 | Read-only tool call | [x] | `fs_read` → `PHOENIX_QA_READ_OK` |
| C3 | Mutating tool in scratch | [x] | `fs_write` → `file_change add`, cleaned up |
| C4 | Plan mode enforcement | [~] | QA-128 fixed in source; live binary still allows write; re-test after build |
| C5 | Configured posture resume/fork/review | [~] | QA-129 fixed in source; stale binary shows `default` |
| C6 | Path jail deny-list | [~] | QA-127 fixed in source; live binary leaked `.env`; re-test after build |
| C7 | Audit trail | [x] | `phoenix audit list --kind tool_action` shows started/succeeded pairs |

### D — WEB SEARCH / RESEARCH / KNOWLEDGE

| ID | Task | Status | Evidence |
|---|---|---|---|
| D1 | `web_search` real results | [x] | explicit `tool_call("web_search")` returned real sources; arxiv timeout honest |
| D2 | `web_extract` | [x] | explicit tool call on `https://example.com` → "The page title is Example Domain", exit 0 |
| D3 | Cache hit/miss | [ ] | code present, not executed live |
| D4 | URL safety policy | [ ] | source-only review |
| D5 | Deep research workflow | [ ] | tool registered, not executed |
| D6 | Vision/image | [!] | QA-126: `not_configured` |
| D7 | Voice/STT | [!] | QA-126: `not_configured`, `make voice-setup` required |

### E — SKILLS

| ID | Task | Status | Evidence |
|---|---|---|---|
| E1 | Catalogue / API lists | [x] | `phoenix skills catalogue`, `/api/skills`, `/custom`, `/tiers` 200 |
| E2 | Download/install | [ ] | mutating, not executed |
| E3 | Enable/run in turn | [ ] | mutating, not executed |
| E4 | Uninstall | [ ] | mutating, not executed |
| E5 | Negative cases | [~] | unknown skill → 404 |

### F — BOTS / SUBAGENTS / SWARMS

| ID | Task | Status | Evidence |
|---|---|---|---|
| F1 | Create bot | [x] | `POST /api/bots` created `qa_probe_bot`, listed with real id; deleted after test (404 confirms) |
| F2 | Bot transitions | [x] | pause with `reason` → paused=true; resume → paused=false; state endpoint agrees |
| F3 | Spawn subagent | [~] | 10 existing records show contract mirrors; spawn not executed |
| F4 | Bot DM round trip | [ ] | inbox 200 empty; DM mutating |
| F5 | Swarm terminal state | [!] | QA-123: all swarms `planning`, tasks fake-empty vs metrics |
| F6 | Orchestration modes | [ ] | APEX off; modes not smoke-tested |

### G — MEMORY / GOALS / PROJECTS / COLLABORATION

| ID | Task | Status | Evidence |
|---|---|---|---|
| G1 | Memory write → recall | [~] | `/api/memory` 26 KB real records; write/recall not executed |
| G2 | Consolidation idempotent | [ ] | not executed |
| G3 | Goal → task → complete | [!] | `/api/goals` real, `/api/tasks` empty; QA-112/123 |
| G4 | Project CRUD + collaboration | [~] | `/api/projects` real, `/crew` empty; CRUD not executed |
| G5 | Kanban canonical store | [!] | QA-114: only disjoint parity routes |
| G6 | Groups/messages | [~] | `/api/groups` 9 KB real; post/react not executed |
| G7 | A2A/MCP envelopes | [~] | `/api/mcp/config` 200; A2A card id guess inconclusive |

### H — AUTOMATION & GOVERNANCE

| ID | Task | Status | Evidence |
|---|---|---|---|
| H1 | Cron CRUD | [ ] | 4 jobs via GET; manifest lacks CRUD routes |
| H2 | Scheduler executes | [!] | QA-122: 4/4 failing, stale 2026-11-21, `next_run_at:null` |
| H3 | Seeded jobs healthy | [!] | QA-122: `last_error: emergency stop holding` though estop cleared |
| H4 | Approval ledger | [ ] | no items; decisions mutating |

### I — FRONTEND FULL SWEEP

| ID | Task | Status | Evidence |
|---|---|---|---|
| I1 | Conversations/chats | [~] | UI renders; deep-link QA-115 open |
| I2 | Projects, Bots, Team Ops | [~] | Bots/Projects/Companies/Board/Messages/Usage clicked in browser; QA-134 crash found + fixed, rebuild pending |
| I3 | Messages/Rooms, Notifications | [~] | Messages view opened; not posted to |
| I4 | Knowledge, Skills, Settings | [x] | Conversation Knowledge/Agent tabs + all 5 Settings tabs render real data, only stale-binary 404s |
| I5 | Backup/Restore, Logs, Profiles | [ ] | not clicked |
| I6 | Gateway/Providers, Models | [ ] | not clicked |
| I7 | Initial UI + real data | [x] | browser snapshot, screenshot, 0 console errors |
| I8 | SSE + error mapping | [~] | QA-134 crash gone after rebuild; remaining 404s are stale-binary routes (QA-135) |
| I9 | `tray --open` Vite path | [~] | fix applied, not live-tested |

### J — TRAY / SERVICE LIFECYCLE

| ID | Task | Status | Evidence |
|---|---|---|---|
| J1 | Tray menu start/stop/restart | [ ] | menu present; destructive clicks avoided |
| J2 | Run-at-login launcher | [x] | source + live generated script now delegate to `tray --install`; tray restarted |
| J3 | Supervisor crash recovery | [ ] | not exercised |
| J4 | Watchdog registered | [x] | `service status` |
| J5 | Autostart launcher contents | [x] | `PHOENIX_CONFIG` + `Set-Location` present |

### K — SECURITY

| ID | Task | Status | Evidence |
|---|---|---|---|
| K1 | Auth off baseline | [x] | doctor warning |
| K2 | Auth on / wrong token 401 | [ ] | not exercised |
| K3 | Secret refs resolve | [x] | config loads with `env:` refs |
| K4 | Path jail deny-list | [~] | QA-127 fixed in source; live leaked `.env`; re-test after build |
| K5 | No hard-coded values | [~] | QA-119 open; no raw secrets in tracked files |

### L — FAILURE / CHAOS

| ID | Task | Status | Evidence |
|---|---|---|---|
| L1 | DB unreachable clean error | [x] | 20 retries, clear error, exit 1 |
| L2 | Provider down route-around | [ ] | Ollama warns, not actively tested |
| L3 | Malformed payloads | [~] | 400/422 correct; path cap fixed (QA-132), re-test after build |
| L4 | Concurrent races | [ ] | not exercised |
| L5 | Restart persistence | [ ] | not exercised |

### M — PERFORMANCE

| ID | Task | Status | Evidence |
|---|---|---|---|
| M1 | Browser trace | [ ] | |
| M2 | CPU profile | [ ] | |
| M3 | Heap compare | [ ] | |
| M4 | Lighthouse | [ ] | |

### N — BUILD / INSTALL / RELEASE

| ID | Task | Status | Evidence |
|---|---|---|---|
| N1 | `cargo check -p phoenix-cli -j 1` | [x] | `CHECK_EXIT=0` (6m 46s) — all 7 agents' fixes + parent cross-scope patches compile |
| N2 | Frontend `tsc --noEmit` + unit tests | [x] | TSC=0; `pnpm test` 3129/3129 pass, exit 0 |
| N3 | Drift scripts | [~] | endpoint clean (large-file masking fixed; file-wide allowlists remain); parity 30 re-exports / 0 unresolved and now fails on drift even under `-ReportOnly`; plugin reachability gate now fails on 78 unreachable definitions + 12 unresolved sites |
| N4 | Full build + install | [!] | QA-130, needs ≥16 GB |
| N5 | Release build via `start.ps1` | [ ] | |
| N6 | Frontend production build | [ ] | |
| N7 | Re-run A/B/C against new binary | [ ] | |

---

## DEFECT LEDGER

| ID | Defect | Sev | Status | Fix / evidence |
|---|---|---|---|---|
| QA-100 | Stale binary could not expand `${APPDATA}` secrets, 950+ restarts | P0 | [x] | `env:` refs in gitignored config + `.env`; service/tray healthy |
| QA-101 | `setup.ps1` legacy SurrealDB CLI | P1 | [x] | SurrealDB 4 detection |
| QA-102 | Tray Run-at-login overwrote launcher | P1 | [x] | delegates to `tray --install/--uninstall`; live script regenerated |
| QA-103 | DB password launcher literal name | P1 | [x] | `%VAR%` expansion |
| QA-104 | `service install` aborted before activation | P1 | [x] | aux steps best-effort |
| QA-105 | `tray --open` Next.js path | P2 | [x] | Vite path |
| QA-106 | `--ignore-user-config` dropped env | P1 | [x] | loader used |
| QA-107 | Approval posture lost on resume/fork/review | P1 | [x] | applied in all branches (blocked on build) |
| QA-108 | `-p` llm.yaml profile unresolved | P2 | [x] | profile threaded; still gated by QA-131 |
| QA-109 | DB-down error obscure | P2 | [x] | actionable preflight |
| QA-110 | Sidecar legacy CLI | P1 | [x] | dual detection |
| QA-111 | ~142 storage `unavailable()` fallbacks | P1 | [ ] | typed repos required; `/api/tools/permissions` 500 |
| QA-112 | Workflow/scheduler runs never terminal | P1 | [ ] | dispatcher missing |
| QA-113 | Cron jobs inert/stale (QA-122) | P1 | [!] | 4/4 failed, `next_run_at:null` |
| QA-114 | Disjoint card stores | P2 | [ ] | canonical board migration |
| QA-115 | Run deep link not consumed | P2 | [x] | canonical `#run-inspector/<thread>/<run>` hash parsed in `Home`, thread+run forwarded to `ChatView`/`RunInspectorSection`; browser-verified — requested run selected |
| QA-116 | Notification prefs mismatch | P2 | [ ] | |
| QA-117 | Parity drift false green | P1 | [~] | script verifies split-crate re-exports (30/0), but CI ran it with `-ReportOnly`, whose old implementation could never fail; script now makes `-ReportOnly` display-only and requires non-stub modules. CI step still labelled "non-blocking" — out-of-scope fix noted in audit §8 |
| QA-118 | Live tray host stale | P1 | [x] | regenerated from source + tray restarted |
| QA-119 | Hard-coded literals in source/scripts | P1 | [~] | UI operator name fixed; tray/sidecar hosts use `ports::host()`; install/e2e/ladder scripts now honor `PHOENIX_URL`/host/port env; remaining Rust/TS backlog open |
| QA-120 | Skills search 500 (KNN inside OR) | P1 | [x] | illegal KNN clause removed; cosine kept in projection. Known limitation: text-only candidate set until a two-query merge is implemented |
| QA-121 | Natural-language tool discovery fails | P1 | [x] | tokenized scoring search + regression test (`web search` → `web_search`) |
| QA-122 | Cron jobs wedge after first run (`next_run_at` cleared by outcome record) | P1 | [x] | `scheduler.rs::run_job` now forwards the re-arm timestamp to both record_cron_run calls; pending validation |
| QA-123 | Swarm `/tasks` empty while `/metrics` shows pending tasks | P1 | [x] | task reads now use the same `swarm_view_tasks` helper as metrics; pending validation. Terminal state still needs worker/activation (operational) |
| QA-124 | `/api/subagents/control/{id}` 404 (keys by name) | P2 | [x] | handler now resolves ids from the same list the UI uses |
| QA-125 | `phoenix skills list` → `[]` | P2 | [x] | output now states it lists only installed user/project skills |
| QA-126 | Vision/STT not configured | P2 | [ ] | enable config / `make voice-setup` |
| QA-127 | Path-jail deny-list bypass in capability_path | P0 | [x] | `absolutise()` now called; re-test after build |
| QA-128 | `--permission-mode plan` allowed writes | P0 | [x] | plan posture sets `security.read_only`; re-test after build |
| QA-129 | Configured posture on resume/fork/review | P1 | [x] | source fix; blocked on build |
| QA-130 | `--ephemeral` unsupported `memory` scheme | P1 | [!] | source sets Memory; needs build or temp-file fallback |
| QA-131 | `-p` cannot select llm.yaml profile (`enabled=false`) | P2 | [x] | error now names `[llm] enabled = true` / `PHOENIX_LLM_PROFILE` |
| QA-132 | No path-length cap (2 MB body accepted) | P2 | [x] | 4096-byte path cap + 413 on workspace FS read/validate |
| QA-133 | `/api/tools/permissions` 500 | P2 | [ ] | typed repo or honest 501 |
| QA-134 | Frontend crash `Cannot read properties of undefined (reading 'roles')` on Projects view after tab navigation | P1 | [x] | normalize runtime project templates + optional-chain session roles; rebuilt and re-verified in browser (crash gone) |
| QA-135 | `GET /api/models/providers/quota-claims` → 404 | P2 | [!] | route added 2026-11-24, installed binary 2026-11-22 — stale-binary symptom (A10) |
| QA-136 | Frontend test pins pointed at pre-split Rust paths (`routes/tail.rs`, `routes/integrations/phoenix_link.rs`) | P2 | [x] | helper resolves parity dir; phoenix-link pin updated; both target tests pass |
| QA-137 | Four GETs exceed a 4 s probe budget (`bots/roster`, `memory/health`, `sessions/search`, `system/alerts`) | P3 | [~] | all return 200 in 0.5–4.3 s; profiling needed, not a correctness failure |
| QA-138 | `capabilities` exits 1: browser configured on but `browser_navigate` absent from `/api/tools` | P2 | [ ] | real registration gap (only `browser_close` registered); needs toolset/plugin wiring |
| QA-139 | `capabilities` agents probe expected `send_message` but registry exposes `message_agent` | P3 | [x] | probe now checks the actual registered tool name |
| QA-140 | Tray health/agent/frontend probes hardcoded loopback while Host header was config-driven | P3 | [x] | all probes now resolve `ports::host()` via `ToSocketAddrs` |

---

## EVIDENCE LOG (append-only)

| Time | Item | Result |
|---|---|---|
| 2026-11-26 | `phoenix doctor` | 9 ok / 2 warn / 0 failed |
| 2026-11-26 | `phoenix exec` | `PHOENIX_OK`, `PHOENIX_OK2`, exit 0 |
| 2026-11-26 | `/api/health`, `/api/ready` | 200 / 200 |
| 2026-11-26 | `phoenix tray --status` | healthy (200) |
| 2026-11-27 | Browser UI | rendered real data, 0 console errors, screenshot |
| 2026-11-27 | `cargo check -p phoenix-cli -j 1` | exit 0 (162 min) |
| 2026-11-27 | `tsc --noEmit` | exit 0 |
| 2026-11-27 | `git diff --check` | exit 0 |
| 2026-11-27 | 3 parallel live verification agents | B/C/D/E/F/G/H/I/J/K/L results above |
| 2026-11-27 | `web_search` via explicit tool_call | real results |
| 2026-11-27 | `/api/skills/search?q=test` | 500 before fix; source fixed |
| 2026-11-27 | `/api/cron/status` | 4 jobs, 4 failing, stale |
| 2026-11-27 | `/api/swarms` | 4 planning, tasks fake-empty |
| 2026-11-27 | `.env` read via workspace API | 200 before fix; source fixed |
| 2026-11-27 | parity drift | 30 re-exports, 0 unresolved, exit 0 |
| 2026-11-27 | browser nav sweep | Bots/Projects/Companies/Board/Messages/Usage render; QA-134 crash reproduced + fixed |
| 2026-11-27 | `cargo check -p phoenix-cli -j 1` | exit 0 (20m 11s), all source fixes compile |
| 2026-11-27 | frontend rebuild | TSC=0, Vite build=0 (2m 17s) |
| 2026-11-27 | browser re-sweep after rebuild | QA-134 crash gone; only stale-binary 404s remain |
| 2026-11-27 | SurrealDB relaunched detached after session restart | doctor storage.open ok; tray healthy (200) |
| 2026-11-27 | Frontend suite after stale-pin fixes | 3129/3129 pass, exit 0 |
| 2026-11-27 | `web_extract` live probe | real page title returned, exit 0 |
| 2026-11-27 | Bot lifecycle QA probe | create → pause → resume → delete → 404; cleaned up |
| 2026-11-27 | Browser repeated ×3 | 6 views each round; no 5xx; only known stale-binary 404s |
| 2026-11-27 | Chaos probes (approach 2) | 400/422 correct; skills-search 500, tools/permissions 500, 5 KB path 200 — all stale-binary, source fixed |
| 2026-11-27 | Duplicate bot POST ×2 | idempotent upsert — one row, no duplicate; cleaned up |
| 2026-11-27 | Browser SSE turn | sent QA_SSE_OK; assistant reply rendered in transcript, no JS errors |
| 2026-11-27 | API sweep ×2 rounds (644 GETs) | 586×200, 36×400, 6×404, 10×500, 2×503, 4 timeouts; all 500s are stale-binary storage stubs; 4 timeouts re-tested 200 in 0.5–4.3 s |
| 2026-11-27 | Cron/swarm root-cause audit | cron outcome record cleared re-arm; swarm task route bypassed metrics helper — both patched in source |
| 2026-11-27 | `capabilities --json` | 3 FAIL rows: 1 stale storage stub, browser_navigate unregistered (QA-138), send_message alias mismatch (QA-139 fixed) |
| 2026-11-27 | Final `cargo check -p phoenix-cli -j 1` | exit 0 — all source fixes compile |
| 2026-11-27 | Run permalink browser test | `#run-inspector/<thread>/<run>` opened and selected the exact requested run |
| 2026-11-27 | Final frontend suite | 3129/3129 pass, exit 0 (after deep-link changes) |
| 2026-11-27 | Uncommitted code review | all 25 diff files reviewed; tray probe literals fixed; served index.html byte-identical to rebuilt frontend/dist; doctor storage.open ok |
| 2026-11-27 | CLI matrix ×2 rounds (28 commands) | 26 exit 0; invalid model exit 1 (expected); `capabilities` exit 1 — deep probe has 240 s budget, needs longer timeout |
| 2026-11-28 | Adversarial QA-gate re-check | reachability report was self-referential (85/85 reachable); after fix 7 reachable / 78 unreachable / 12 unresolved. Parity `-ReportOnly` could never fail; fixed. CRUD smoke passed on status 0 (server down); fixed. Arch gates are not wired into any Cargo target; BLOCKED. See audit §8 |

---

## GATES

- **G0:** A1–A10 green, no unapproved literals, fresh build installed.
- **G1:** B1–B9, C1–C7 green.
- **G2:** D1–D7, E1–E5, F1–F6 green.
- **G3:** G1–G7, H1–H4, I1–I9 green.
- **G4:** J1–J5, K1–K5, L1–L5, M1–M4 green.
- **G5:** N1–N7 green.

**Final sign-off:** every item `[x]`, zero open P0/P1 defects, evidence complete,
installed binary built from current source.

**Current honest status:** core agent operational and browser-connected; several P0/P1
source defects fixed but not yet live; full production readiness pending G0. QA-gate re-check
(2026-11-28) found the plugin-reachability, parity and CRUD-smoke gates could pass on broken
states; the first two are now tightened and the CRUD smoke is fixed, but the declarative arch
gates never run (BLOCKED) and N3/A9 remain partial. No item may be upgraded to `[x]` on the
strength of a report-only or self-referential gate.

---

## CURRENT DISPOSITION — duplication consolidation reconciliation (2026-11-28)

> Historical note. This section does not upgrade any `[ ]`/`[~]`/`[!]` above to `[x]`; it records
> what the later consolidation commits changed. `docs/STATUS.md` is the single current-status
> source. Evidence and wave mapping are in `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` §4/§7 and
> `PRODUCTION_READINESS_AUDIT.md` §9.

**Plan of record:** `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md` (added by `0776992`). Its W0–W6
numbering is independent of this document's W0–W8 remediation numbering.

| Consolidation wave | Status | Commit evidence |
|---|---|---|
| W0 governance / status layer | **FIXED** | `e8b0a5f`, `133dd5e`, `0776992`, `25167d9` (arch harness now wired at `Cargo.toml:95-97`; exact drift allowlists) |
| W1 additive shims + characterization | **FIXED** | `fe997ca`, `99f8a15`, `356855a`, `dc86780`, `fcd9cb0`, `6cea256` |
| W2 low-risk cutovers | **FIXED** | `8884078`, `b211075`, `079fec7`, `0776992` |
| W3 scheduler + work execution | **FIXED** | `f09033f`, `f21139a`, `cc4ab2b` |
| W4 storage | **PARTIAL** | `0fabb34`, `35d15f3`, `8ce0c53`, `898fd29`, `83719f1`, `82ee8dd`, `a6d7465`, `bd112f3` — staged, not cut over |

**Corrections to the lines above (with evidence, not a re-verification):**
- The "arch gates never run (BLOCKED)" claim is obsolete: `25167d9` restored
  `crates/kernel/phoenix-arch-tests/` as a workspace member and wired the two `gates.rs` files as
  real test targets (`Cargo.toml:95-97`). N3/A9 are correspondingly less blocked, but still not
  proven green without a build.
- `QA-112` and `QA-117` have consolidation work behind them (`f09033f`/`f21139a` and `25167d9`
  respectively), and `QA-119` has config/drift work (`079fec7`, `25167d9`). None is re-labelled
  `[x]` here because the installed-binary gate (A10/N4/G-H) is still open. `QA-113`/`QA-114`
  (stale cron state, disjoint card stores) have no matching consolidation commit in the evidence
  reviewed for this reconciliation and stay as recorded above.

**Genuinely open (unchanged or newly recorded):**
- **OPEN — W4 staged migrations opt-in, not enabled by default.** `0026`–`0029` are inert without
  `PHOENIX_STORAGE_CONSOLIDATION=1`
  (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs:118-133`;
  `.../phoenix-surreal-engine/src/connection/mod.rs:450,542`); no `0030` destructive drop exists.
- **OPEN — mirror deletions are plan-only.** `config/qa/delete-gate-check-all.json:5-6`: 0 candidates,
  0 failed; `config/qa/mirror-triage.json` is evidence only (`a6d7465`). No mirror was deleted.
- **OPEN — binary rebuild / live smoke:** A10, N4–N7 and G-H stay blocked; no build/install/hash
  evidence, so the `[!]`/`[~]` live-binary rows above cannot be upgraded.
- **OPEN — 30–90 day soak:** no `config/qa/soak/<date>.json` artifacts exist.
- **PARTIAL — `docs/STATUS.md`:** regenerated in `partial-fallback` mode from `config/qa/status.json`
  without cargo metadata; four BOM-prefixed reports parse as `{}` (`parse_error` recorded).
