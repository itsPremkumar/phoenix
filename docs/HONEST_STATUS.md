Historical snapshot as of 2026-11-20. Current status: docs/STATUS.md.
# Phoenix — Honest Status (what "fully working" really means)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-11-20. This file exists to be straight with the operator.

## What IS working right now (verified live)
- `phoenix serve` running; `/api/health` → `{"status":"ok","version":"0.1.0"}`
- External SurrealDB on the configured endpoint (see `config/endpoints.json`) with ns/db `phoenix`
- UI (built frontend on :8181) renders correctly with seeded data — verified by
  screenshots: full nav, Gateway online, Bots (23, health 1.00), Projects (16),
  Companies (2 rich workspaces), Messages rooms, Notifications, presets.
- AI agent chat path: SSE streaming through the browser relay was verified in an
  earlier session (text deltas, tool calls, final answer rendered).
- All source compiles: `cargo check --workspace` → CHECK_EXIT 0, 0 errors.
- Frontend: `tsc` clean, 3107/3107 unit tests pass.
- ~185 fix commits across 11 rounds (security, envelopes, error propagation,
  data honesty, UI state races, path jail, schema retry, etc.).

## What is NOT working / is debt (cannot be waved away)
1. **The installed binary is stale.** `%APPDATA%\phoenix\bin\phoenix.exe` is dated
   11/19 08:02 — it does NOT contain any of this session's fixes. The fixes are
   in source and compile, but a full debug build (~400 crates, 1 GB link) on this
   ~5.9 GB machine with ~0.5–1.7 GB free takes hours and has been interrupted by
   server restarts several times. Until it finishes and is installed, the running
   service does not have the fixes (e.g. subagent spawn still 500s).
2. **Workflow execution is a ledger shell.** `/api/workflows/*` persists runs and
   events but no handler dispatches a node to a real executor; runs never reach a
   terminal state. Real engines exist in the workspace but are not wired to the
   API. This is multi-crate work, not a quick fix.
3. **~163 compat-store `unavailable()` stubs**, ~10 on live paths (tool
   permissions, channels, brain, project instructions, recipe runs). Some need
   new typed repositories + schema.
4. **Disjoint card stores** (Company-OS work items, workspace Board, Kanban
   plugin, legacy company_board) are not reconciled.
5. **Cron jobs** created via `/api/cron/jobs` are inert (scheduler never constructed).
6. **Notification prefs** switches only mute the local bell; the delivery path
   reads a different table.
7. **In-app browser 502s**: the desktop browser proxy intermittently returns 502
   for some assets/API reads; the same endpoints return 200 from the shell.

## Why "100% every feature fully working" is not achievable in one pass
Items 2–6 are architectural: they require building an execution engine, new
repositories, schema migrations, and a card-store consolidation — days of work
across many crates, not a single bug-fix pass. They are documented with exact
file:line and minimal-fix plans in `PRODUCTION_READINESS_PLAN.md` and
`BUG_HUNT_LOG.md`.

## The realistic immediate goal
Finish the in-progress debug build, install it, restart the service, re-seed,
and re-verify. That makes all ~185 committed fixes live and the app stable.
Then tackle the architectural items in the order in the readiness plan.

## Auth boundary and plugin reachability (2026-11-27)

- The browser shell (HTML/JS/CSS: `/`, `/bots/*`, `/assets/*`) is intentionally
  unauthenticated. It is static code and carries **no operator data**; the
  HttpOnly session cookie is verified only by `/api/*` handlers.
- With auth enabled, an unknown `/api/*` path now returns **401** when no valid
  credential is presented. Known routes keep their own 401/403/404 semantics,
  and a credentialed caller still gets 404 for a genuinely unknown path. The
  guard is in `crates/hosts/phoenix-api/src/lib.rs` and uses a response marker
  so a legitimate 404 from a known handler is never rewritten.
- "No duplicate plugins" is now checked architecturally as well as by byte
  hash: `scripts/qa-plugin-reachability.ps1` writes
  `config/qa/plugin-reachability.json` and runs as a blocking CI check. A
  registered plugin with no `activate()` contribution reaching a runtime seam
  or call site is a failure even if no function body is duplicated.
