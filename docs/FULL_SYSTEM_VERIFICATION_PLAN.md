# Phoenix — Full System Verification & Bug-Fix Plan

Goal: prove the entire Phoenix agent works in real time — every feature, the
frontend fully wired to the backend, all bugs found and fixed, production ready.

## Phase 0 — Baseline (done)
- All codes merged into `main` (5 commits), working tree clean.
- `cargo check --workspace -j 1` clean; release build clean; new binary installed.
- doctor = 9 ok / 0 failed; /api/health = 200; exec real tool turn = exit 0.
- DB cleaned (demo/test rows removed, 16 skill_doc kept, no reseed on restart).

## Phase 1 — Frontend inspection (browser)
1. Open http://127.0.0.1:3000 in a real browser.
2. Capture console logs (errors/warnings) and network requests.
3. Verify app shell renders; identify every view/route the UI exposes.
4. Confirm the API base URL the UI uses matches the backend (127.0.0.1:8181).

## Phase 2 — API surface audit
1. Enumerate all `/api/*` routes from the router source.
2. Probe each with safe GET requests; record status codes and error shapes.
3. Identify 404/500/401/405 that indicate broken wiring.
4. Compare route list against what the frontend calls.

## Phase 3 — Real-time end-to-end (drive the UI)
1. Type a prompt in the UI that triggers a tool call (fs_list_dir).
2. Watch the streaming response, tool-call events, and turn completion.
3. Confirm the thread/run persisted in SurrealDB.
4. Confirm the UI shows the same result (no silent failures).

## Phase 4 — Feature sweep
Verify each major subsystem through the API/UI:
- models/providers, health/ready/status
- threads + runs + streaming + cancel
- tools (code mode, filesystem, shell policy)
- memory / skills / recipes / harness
- swarm / delegation / workforce / company
- governance / approvals / audit
- automations / cron / jobs
- auth / identity / permissions
- websocket transports (voice, browser stream)

## Phase 5 — Fix everything found
For each defect: reproduce → root cause → minimal fix → re-verify.
Never delete a feature to make a check pass.

## Phase 6 — Final gate
- doctor, health, ready, UI render, UI-driven prompt, DB persistence, tray.
- Write `FULL_SYSTEM_VERIFICATION_REPORT.md` with results and evidence.
