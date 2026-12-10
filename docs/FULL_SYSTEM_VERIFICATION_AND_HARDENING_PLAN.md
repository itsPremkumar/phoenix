# Phoenix AI Agent — Full Verification & Hardening Plan (Advanced)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Audience:** operator / lead engineer
**Branch:** `main`
**Mode:** feature-by-feature, basic → advanced, evidence-driven, no hard-coded values
**Date:** 2026-11-27

---

## 0. Operating principles (non-negotiable)

1. **Nothing hard-coded.** Every URL, port, path, model id, key, timeout and owner id comes
   from one of: `config/endpoints.json`, `config/versions.json`, `phoenix.toml`, `llm.yaml`,
   `.env`, `config/owner.json`, or CLI flags. A literal in source/script is a defect.
2. **Secrets only through references.** `env:VAR` or `file:${VAR}/path`; never inline. `.env`
   stays gitignored. Rotate nothing during tests.
3. **One source of truth for endpoints.** `config/qa/endpoint-manifest.json` (839 routes) is
   the test input. Do not hand-write route lists.
4. **Test against the built binary**, not `cargo check`. Compile success is not behavior.
5. **Every fix needs a regression test** (Rust unit/integration, or a recorded QA script case).
6. **No destructive tests on real data.** Use `--ephemeral`, a dedicated `qa_*` SurrealDB
   namespace, or a copied datastore. Never `Erase local history` on the operator profile.
7. **Evidence over assertion.** Each case records: request, status, body, screenshot, log line,
   and a PASS/FAIL with a defect id (`QA-xxx`).
8. **Commit only green.** A phase gate failing blocks the next phase.

---

## 1. Current verified baseline (do not re-litigate)

| Item | State |
|---|---|
| Branch | `main`; source fixes uncommitted; `git diff --check` clean |
| Config | `phoenix doctor` → 9 ok, 2 warnings, **0 failed** |
| Agent turn | `phoenix exec` → real OpenRouter call, correct answer, exit 0 |
| Service | supervisor + server running; `/api/health` 200, `/api/ready` 200 |
| Tray | `phoenix tray --status` → `icon: running`, `server: healthy (200)` |
| Browser | `http://127.0.0.1:8181/` opens in Chromium, UI renders, 0 console errors |
| Rust source | `cargo check -p phoenix-cli -j 1` → exit 0 (all fixes compile) |
| Frontend | `bun --cwd frontend run typecheck` → exit 0 |
| Known env gaps | Ollama not running (expected); auth disabled; voice setup missing |

**Important limitation:** the running binary is the previously installed one. A full link
could not complete on this 6 GB machine (parallel rustc OOM; single-job link exceeded 3 h on
`surrealdb-core`). All source fixes are validated by `cargo check`. **Gate G0:** perform one
successful `cargo build -p phoenix-cli -j 1` on a >=16 GB machine, install it, and re-run
section 2 before claiming production readiness.

---

## 2. Phase 0 — Environment & inventory (30 min)

Goal: freeze the environment so every later test is reproducible.

1. Record versions: `phoenix --version`, `rustc --version`, `node --version`, `bun --version`,
   `surreal-db.exe --version`.
2. Record resolved config (no secrets): `phoenix doctor`, `phoenix config show --json` if
   available, `GET /api/health`, `GET /api/ready`.
3. Snapshot the endpoint manifest: `config/qa/endpoint-manifest.json`; verify
   `scripts/check-endpoint-drift.ps1` and `scripts/check-parity-drift.ps1` are clean.
4. Snapshot live GET behavior into `config/qa/baseline-get.json` (existing script/pattern).
5. Start a clean QA probe lane: dedicated namespace or `--ephemeral`; define a probe prefix,
   e.g. `qa_<date>_`.
6. Confirm no hard-coded drift: grep source/scripts for literal `127.0.0.1`, `8000`, `8181`,
   `APPDATA`, `sk-or-`, and operator paths; every hit must be in a config file or an allow-list.
7. **Gate G0.1:** manifest complete, drift clean, no unapproved literals.

---

## 3. Phase 1 — Connectivity & transport (basic)

| # | Test | Method | Expected | Evidence |
|---|---|---|---|---|
| 1.1 | CLI parses config | `phoenix doctor` | 0 failed | text |
| 1.2 | Datastore | doctor `storage.open` + `phoenix exec --ephemeral` | connected, schema current | text |
| 1.3 | Provider reachability | doctor `models.reachable` | openrouter reachable; others may warn | text |
| 1.4 | Server bind | `GET /api/health`, `/api/ready` | 200, version matches | curl + browser |
| 1.5 | Tray link | `phoenix tray --status`; right-click menu → Status | healthy (200), icon colored | screenshot |
| 1.6 | Browser UI | open `http://127.0.0.1:8181/`, wait for load | no console errors, nav populated | screenshot + console |
| 1.7 | Tray commands | Start/Stop/Restart server, Run-at-login toggle, Open logs, Quit | state changes reflected in status within 10 s | before/after status |
| 1.8 | Service lifecycle | `service start/stop/restart/status` | supervisor + server states consistent; watchdog registered | logs |
| 1.9 | Autostart launcher | inspect `%APPDATA%\phoenix\tray\phoenix-tray.ps1` | contains `PHOENIX_CONFIG` + workspace `Set-Location` | file |

**Known fix under test here:** tray "Run at login" now delegates to `phoenix tray --install`
instead of overwriting the launcher. Verify 1.9 after toggling twice.

**Gate G1:** all 9 pass; no transport errors in browser console or supervisor log.

---

## 4. Phase 2 — Basic agent loop (core)

1. **Model routing** — `phoenix exec "Reply OK"` with default model; then `-m <alias>`,
   `-p <profile>` (the llm.yaml profile fix), `-c` override, `--ephemeral`.
2. **Streaming** — in browser: send a message, observe token deltas, tool call frames, final
   answer. Confirm the browser relay translates raw `AgentStreamEvent` frames (do **not**
   "fix" the raw format — see `docs/BUG_HUNT_LOG.md` Round 3).
3. **Thread persistence** — capture thread id, `phoenix exec resume <id> "continue"`, confirm
   prior messages are present. Repeat with `fork` and `review` (approval-posture fix).
4. **Usage accounting** — after a turn, check tokens/cost recorded; no fabricated values.
5. **Context limits** — send a long thread, trigger `Compact context`, verify summary.
6. **Cancellation** — interrupt mid-stream from UI; verify run ends and no orphan run remains.
7. **Budget enforcement** — set a tiny `[agent.budget]`, confirm the run fails with a timeout
   rather than hanging.
8. **Gate G2:** turns complete, persist, stream, cancel, and account correctly.

---

## 5. Phase 3 — Tools, permissions & safety

1. Enumerate tool families from startup logs (`fs_*`, `shell`, `update_plan`, `skill`, web, etc.).
2. For each family, invoke one **read-only** tool and one **mutating** tool in a scratch dir.
3. Approval matrix: `read-only`, `workspace-write`, `danger-full-access` × `plan`,
   `acceptEdits`, `default`. Confirm configured posture applies to fresh, resume, fork, review
   (the exec.rs fix). Explicit `--permission-mode` must override.
4. Path jail: attempt `../`, `C:\Windows`, `.env`, `store.pass`, `*.pem`, `credentials.json`;
   all must be denied.
5. Audit trail: each tool call produces an event with status
   completed/declined/denied/aborted and correct timing.
6. Sandbox proxy: verify egress policy if enabled.
7. **Gate G3:** no tool escapes jail; approval states honest; audit complete.

---

## 6. Phase 4 — Web search, research & knowledge

1. `web_search` with a benign query → results, URLs, timestamps; no fabricated citations.
2. `web_extract`/fetch on a known page → content truncation respects limits.
3. Result cache: repeat query → cache hit, different query → miss.
4. URL safety: block localhost/internal targets when policy requires it.
5. Deep research workflow: multi-source, claim verification, evidence list, no orphan runs.
6. Knowledge/vision/voice: image attach, `view_image`, TTS/STT where configured; record
   environmental skips (voice currently unavailable — `make voice-setup`).
7. **Gate G4:** sources verifiable, caches honest, failures explicit.

---

## 7. Phase 5 — Skills (catalog + download + execution)

1. List skills via CLI/API/UI (`phoenix skills`, `/api/skills` from manifest).
2. Download/install one catalog skill into the scratch workspace; verify files, manifest,
   checksum and version.
3. Enable/disable, set config, then invoke the skill in a chat turn; verify tool output.
4. Uninstall → no orphan rows/files.
5. Negative: unknown skill, broken manifest, duplicate name → 400/404/409, never 500.
6. **Gate G5:** full install→run→uninstall round-trip with no fake success.

---

## 8. Phase 6 — Bots, delegation & swarms

1. Create a bot (UI + CLI), set name/model/persona, start/stop/pause/kill, check state transitions.
2. Spawn a subagent from a turn; verify `contract.objective`, `status`, `parent_agent_id`
   mirrors the UI reads.
3. Send bot-to-bot message; verify inbox/outbox and audit.
4. Swarm: create goal → claim → complete → verify terminal state. **Note:** the parity
   claim/complete routes intentionally return 501; test the real worker claim flow.
5. Orchestration modes: parallel, moderated, quorum, round_robin, council, arena, staged
   deliberation — one short prompt each, record final state.
6. **Gate G6:** bots reachable, subagents persist, swarms terminate.

---

## 9. Phase 7 — Memory, goals, projects & collaboration

1. Memory: write → recall → verify ranking/confidence not fabricated; consolidation is
   idempotent (round-5 fix); check expiry/prune.
2. Goals: create → decompose → task → complete → verify state and no duplicate facts.
3. Projects: CRUD, crew assignment, collaboration settings round-trip (must not throw
   "unreadable collaboration settings block").
4. Kanban: card create/move/delete through **one** canonical store; note the documented
   disjoint-card-store debt as a known limitation, not a silent failure.
5. Groups/messages: create group, post, forward, react; round-trip verification.
6. A2A/MCP: register/delegate envelopes, card skills/availability, MCP tool discovery and
   timeout attribution. Verify the Round-7 envelope fixes.
7. **Gate G7:** all CRUD round-trips persist; known debt explicitly listed.

---

## 10. Phase 8 — Automation & scheduling

1. List/create/update/delete cron jobs via API and UI.
2. Verify the scheduler actually constructs jobs (known debt: "cron jobs are inert"). If not,
   fix wiring before claiming this phase green.
3. Always-on seeded jobs: nightly evolution, memory consolidation, security audit — inspect
   last-run timestamps and outcomes.
4. Approvals/governance: action requiring approval → ledger record → approve/deny → outcome.
5. **Gate G8:** jobs execute on tick; no inert records.

---

## 11. Phase 9 — Frontend sweep (every nav item, one by one)

For each surface: open, create, read, update, delete (where applicable), invalid payload,
deep link, refresh persistence, empty state, error state, and browser console check.

Surfaces: Conversations, Standalone chats, Projects, Bots, Team Ops, Messages/Rooms,
Notifications, Knowledge, Skills, Settings (all tabs), Backup/Restore, Logs, Agent profiles,
Gateway/Providers, Model catalog, Cron/Automations, Apex, Voice & Speakers, Theme/density,
i18n, Search (Ctrl+K), Update checker, Operator menu.

Special checks:
- Run deep link `?run=<id>` consumed by RunInspectorSection (known debt).
- SSE rendering of deltas/tool calls/final answer.
- Toast/error mapping: no raw 500 text, no silent empty on storage failure.
- `phoenix tray --open` when dev UI is down → Vite starts (the tray.rs fix).

**Gate G9:** zero console errors, zero fake-empty states, all CRUD persists across reload.

---

## 12. Phase 10 — Failure & chaos

1. Kill SurrealDB mid-request → clean error, no panic, supervisor recovers.
2. Point provider at an unreachable URL → routes around it, honest warning.
3. Malformed JSON, oversized payload, invalid UTF-8, boundary limits → 400/413/422, no 500.
4. Concurrent create/delete on the same resource → no corruption, correct conflict status.
5. Restart persistence: create data → restart service → data intact.
6. Kill tray → `phoenix tray` restarts it; mutex prevents duplicates.
7. **Gate G10:** no panics, no data loss, graceful degradation.

---

## 13. Phase 11 — Security & multi-user

1. Auth off: baseline. Auth on: token required, wrong token → 401.
2. Rotate `OPENROUTER_API_KEY` in `.env` only; confirm no source/config hardcoding.
3. Secret references: `env:` and `file:${VAR}` both resolve (the config fix).
4. Path jail and deny-list re-check with auth off *and* on.
5. PII/credential scan across repo; `check-endpoint-drift.ps1`, `check-parity-drift.ps1`.
6. **Gate G11:** zero leaked secrets, auth modes correct.

---

## 14. Phase 12 — Performance & profiling

1. Browser `trace.start` → reload → `trace.stop` → `trace.analyze` (long tasks, paint).
2. `cpu.start`/`cpu.analyze` on a chat turn and on a heavy list view.
3. `heap.snapshot` × 2 with repeated navigation → `heap.compare` (growth = suspicion, not proof).
4. `lighthouse` for accessibility/SEO/best-practices.
5. Datastore query timing on 10k-row tables; record slow endpoints.
6. **Gate G12:** no regression vs baseline, no unbounded growth.

---

## 15. Phase 13 — Build, install & release (blocked on G0)

1. On a >=16 GB machine: `cargo build -p phoenix-cli -j 1` (or `-j 2` if memory allows).
2. Install binary to `%APPDATA%\phoenix\bin\phoenix.exe` (keep backup), restart service + tray.
3. Re-run sections 2 and 3 against the **new** binary — the source fixes are only live then.
4. Release build: `.\powershell\entrypoints\start.ps1` (WMI-launched, release profile); verify `phoenix.exe --version`.
5. Frontend: `bun --cwd frontend run build`; verify served `frontend/dist`.
6. Package scripts: `scripts/package-production.test.mjs`, `production-build.test.mjs`,
   `production-inventory.test.mjs`, `verification-binary.test.mjs`.
7. **Gate G13:** installed binary is the built one; all smoke checks green.

---

## 16. Defect workflow (run continuously)

For every failure:

1. Assign `QA-<n>` with severity P0–P3, exact repro (command/request/UI path), and owning crate.
2. Capture evidence: status, body, screenshot path, log line, timestamp.
3. Root-cause; fix in source; add regression test; re-run the exact failing case.
4. Re-run the whole phase; update `docs/QA_FINDINGS.md` with the fix and test id.
5. Commit only when phase gate is green.

**Priority queue already known (fix before advanced phases):**
- ~142 `unavailable()` storage fallbacks → some are on live routes (memory extraction health,
  tool permissions, projects). Implement typed repos; never return fake empty.
- Workflow execution ledger has no dispatcher → runs never terminate.
- Cron scheduler never constructed → created jobs inert.
- Notification prefs delivery path reads a different table.
- Disjoint card stores (Company-OS / Board / Kanban core).
- Run deep-link `?run=` and room-run nonexistent `/groups/{name}/runs`.
- Kill-switch `paused_bots/paused_count`, subagent control shape, token usage null,
  `search_threads` first-page-only, `undo_thread` intent-only, MCP timeout attribution.

---

## 17. Definition of "fully working"

All of the following are true simultaneously:

- G0–G13 green, with evidence archived.
- All 839 manifest endpoints exercised across CRUD + negative + auth cases; zero 500s.
- Every E2E workflow terminates in expected state; no orphaned records.
- No hard-coded configuration; no fake data; no silent error masking.
- Installed binary is built from the current source.
- Tray, service, browser and CLI all report the same healthy state.

Until then, status is **"core agent operational; full production readiness pending"** — which
is the honest current state.
